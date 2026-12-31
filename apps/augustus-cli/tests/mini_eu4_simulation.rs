// SPDX-License-Identifier: GPL-3.0-only

use std::sync::LazyLock;
use std::{cell::Cell, fs, path::Path, time::Instant};

use augustus_cli::HeadlessRun;
use augustus_core::{
    Command, DirtyDomains, EventKind, EventSink, FaithBlock, FaithResourceKind,
    FaithResourceStatus, FaithResourcesView, FervorExpectation, FervorFocusChangeReason, GameDate,
    GovernmentProgressRules, GovernmentReformAction, GovernmentReformBlock, LedgerPolicy,
    ModifierKey, ModifierSource, MonarchPowerKind, Money, PoliciesView, PolicyBlock,
    PolicyChangeReason, PolicyFreeBaseSource, PolicyStatus, PolicySupportGapCode, PoliticsRules,
    ProvinceKind, QueryRequest, QueryResponse, SAVE_SCHEMA_VERSION, SaveCodec, SaveEnvelope,
    SavedGame, Simulation, UnitKind, World,
    debug::{
        DebugCommand, DebugContext, DebugOutcome, execute_debug,
        protocol::{SessionEvents, SessionRead},
    },
    query::{ParliamentEligibility, ParliamentPhaseView, QueryError, build_policies},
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
            class: Default::default(),
            expected: None,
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
        rules_selection: Default::default(),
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
        vec![
            (
                ModifierKey::GoverningCapacity,
                augustus_core::ModifierValue::Flat(Money::from(50))
            ),
            (
                ModifierKey::MaxAbsolutism,
                augustus_core::ModifierValue::Flat(Money::from(-1))
            ),
        ]
    );
    assert!(beta.unsupported_modifiers.is_empty());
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
fn parliament_query_follows_seat_and_focus_after_reform_spending() {
    let (mut world, mut simulation) =
        t7_ai_world(&["alpha_reform"], &["alpha_reform"], &["alpha_reform"], "");
    // 只让一国花费改革点获得议会能力，切换焦点时能辨认出错投的余额。
    let start = simulation.clock().date();
    let date = next_month_start(start);
    simulation.advance_days(&mut world, days_until(start, date), None);
    let quote = world.quote_government_reform("FRA", "gamma_reform", date, None);
    world
        .execute(
            Command::EnactGovernmentReform {
                country: quote.country,
                reform_id: quote.reform_id,
                expected_government: quote.expected_government,
                expected_current: quote.expected_current,
                expected_cost_milli: quote.expected_cost_milli,
            },
            date,
        )
        .unwrap();
    let revision = world.change_log().revision;
    let query = |viewer, policy, request| world.execute_query(&viewer, &[], policy, date, &request);
    let player = |tag: &str| SeatSyncTarget::Country(tag.into());
    let observer = |focus: Option<&str>| SeatSyncTarget::Observer {
        focus: focus.map(str::to_owned),
    };
    let parliament = |viewer, policy| {
        let QueryResponse::Parliament(view) = query(viewer, policy, QueryRequest::Parliament)
        else {
            panic!("expected parliament view");
        };
        view
    };
    let fra = parliament(player("FRA"), LedgerPolicy::Standard);
    assert_eq!(fra.country, "FRA");
    assert_eq!(fra.as_of, date);
    assert_eq!(fra.has_parliament, Some(true));
    assert_eq!(fra.eligibility, ParliamentEligibility::Ordinary);
    assert!(fra.can_submit && !fra.read_only);
    assert_eq!(fra, parliament(player("FRA"), LedgerPolicy::Limited));
    let QueryResponse::GovernmentSummary(government) = query(
        player("FRA"),
        LedgerPolicy::Limited,
        QueryRequest::GovernmentSummary,
    ) else {
        panic!("expected government summary");
    };
    assert_eq!(fra.reform_progress_milli, government.reform_progress_milli);
    let focused = parliament(observer(Some("FRA")), LedgerPolicy::Limited);
    assert!(focused.read_only && !focused.can_submit);
    assert_eq!(focused.reform_progress_milli, fra.reform_progress_milli);
    let switched = parliament(observer(Some("ENG")), LedgerPolicy::Standard);
    assert_eq!(switched.country, "ENG");
    assert_eq!(switched.eligibility, ParliamentEligibility::Ineligible);
    assert!(switched.read_only && !switched.can_submit);
    assert_ne!(switched.reform_progress_milli, fra.reform_progress_milli);
    assert_eq!(
        switched.reform_progress_milli,
        world.country("ENG").unwrap().reform_progress_milli
    );
    for viewer in [observer(None), observer(Some("XXX")), player("XXX")] {
        assert_eq!(
            query(viewer, LedgerPolicy::Standard, QueryRequest::Parliament),
            QueryResponse::Error(QueryError::NoCountry)
        );
    }
    assert_eq!(world.change_log().revision, revision);
}

fn parliament_opening(national_threshold: u32) -> OpeningWorld {
    parliament_preferences(national_threshold, "", "", "")
}

fn parliament_preferences(
    national_threshold: u32,
    quay: &str,
    docks: &str,
    favor: &str,
) -> OpeningWorld {
    assembly_overlay(national_threshold, quay, docks, favor, |_| {})
}

fn assembly_overlay(
    national_threshold: u32,
    quay: &str,
    docks: &str,
    favor: &str,
    configure: impl FnOnce(&dyn Fn(&str, &str)),
) -> OpeningWorld {
    let overlay = tempdir().unwrap();
    let write = |relative: &str, text: &str| {
        let file = overlay.path().join(relative);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    };
    let map = fs::read_to_string(Path::new(ROOT).join("map/default.map")).unwrap();
    write(
        "map/default.map",
        &format!("{map}\ncontinent = \"continent.txt\"\n"),
    );
    write("map/continent.txt", "island = { 1 2 3 4 5 6 }");
    write(
        "common/static_modifiers/assembly.txt",
        "seat_in_parliament = { local_tax_modifier = 0.07 }",
    );
    write(
        "common/scripted_triggers/assembly.txt",
        &format!(
            "has_reached_seat_threshold = {{ current_size_of_parliament = {national_threshold} }}
         halved_parliament_bribes = {{ has_country_flag = waiver ai = no }}"
        ),
    );
    write("common/defines/government.lua", GOVERNMENT_DEFINES);
    write(
        "common/defines/assembly.lua",
        r#"
        NDefines.NCountry.NUM_PARLIAMENT_ISSUES = 2
        NDefines.NCountry.PARLIAMENT_DEBATE_DURATION = 1
        NDefines.NCountry.PARLIAMENT_BACKING_PERCENTAGE = 0
        NDefines.NCountry.PARLIAMENT_CHANCE_OF_DECISION = 100
        NDefines.NCountry.PARLIAMENT_PRESTIGE_HIT = -5
        NDefines.NCountry.PARLIAMENT_EFFECT_DURATION = 1
    "#,
    );
    write("common/governments/mini.txt", GOVERNMENT_DECLARATIONS);
    write("common/government_reforms/mini.txt", T7_REFORMS);
    write("common/government_ranks/mini.txt", GOVERNMENT_RANKS);
    write(
        "history/countries/FRA - Fen.txt",
        "government = monarchy\ntechnology_group = belt\ncapital = 2\nadd_government_reform = alpha_reform\nadd_government_reform = gamma_reform\n",
    );
    write(
        "history/countries/ENG - Ember.txt",
        "government = monarchy\ntechnology_group = belt\ncapital = 5\n",
    );
    write(
        "common/parliament_issues/motions.txt",
        &r#"
        quay = { $quay category = 2 allow = {} effect = { add_dip_power = 7 }
                 modifier = { development_cost = -0.08 } }
        docks = { $docks category = 2 allow = {} effect = { add_dip_power = 4 }
                  modifier = { development_cost = -0.03 } }
    "#
        .replace("$quay", quay)
        .replace("$docks", docks),
    );
    write(
        "common/parliament_bribes/concessions.txt",
        &r#"
        favor = { $favor trigger = { prestige = 10 } effect = {
            if = { limit = { halved_parliament_bribes = yes } add_prestige = -0.5 }
            else = { add_prestige = -1 }
        } }
    "#
        .replace("$favor", favor),
    );
    write(
        "decisions/assembly.txt",
        r#"
        country_decisions = {
            fund = { potential = {} allow = {} ai_will_do = { factor = 0 } effect = { add_prestige = 10 } }
            waive = { potential = {} allow = {} ai_will_do = { factor = 0 } effect = { set_country_flag = waiver } }
            spend = { potential = {} allow = {} ai_will_do = { factor = 0 } effect = { add_prestige = -1 } }
        }
    "#,
    );
    configure(&write);
    let mut layers = ContentStack::single_base(ROOT).layers().to_vec();
    layers.push(ContentLayer {
        id: "mod:assembly".into(),
        kind: LayerKind::Mod,
        source: MountSource::Directory(overlay.path().to_owned()),
        replace_paths: vec![],
    });
    OpeningWorld::load_from_stack(&ContentStack::from_layers(layers)).unwrap()
}

#[test]
fn parliament_ai_distinguishes_offer_chance_from_conditional_preferences() {
    use augustus_core::ParliamentPhase;
    let favored = "chance = { factor = 20 } ai_will_do = { factor = 1 }";
    let boosted = "ai_will_do = { factor = 1 modifier = { factor = 3 ai = yes } }";
    let veto = "ai_will_do = { factor = 1 modifier = { factor = 0 ai = yes } }";
    let unknown =
        "ai_will_do = { factor = 1 modifier = { factor = 2 missing_vote_condition = yes } }";
    for (first, second, fee, winner) in [
        (favored, boosted, "", Some("docks")),
        (favored, veto, "", Some("quay")),
        (unknown, veto, "", None),
        (favored, boosted, unknown, None),
        (favored, boosted, veto, None),
    ] {
        let opening = parliament_preferences(2, first, second, fee);
        let mut w = opening.state().clone();
        let mut sim = Simulation::new(opening.start_date());
        sim.advance_days(&mut w, 20, None);
        let date = sim.clock().date();
        for _ in 0..2 {
            w.execute(
                Command::EnactDecision {
                    country: "FRA".into(),
                    decision_id: "fund".into(),
                },
                date,
            )
            .unwrap();
        }
        for id in ["quay", "docks"] {
            assert!(
                w.quote_parliament_issue("FRA", id, date, Some(&["FRA"]))
                    .unwrap()
                    .bribes
                    .contains("favor")
            );
        }
        sim.advance_days(&mut w, 31, Some("ENG"));
        match &w.country("FRA").unwrap().parliament().phase {
            ParliamentPhase::Enacted { issue_id, .. } => {
                assert_eq!(Some(issue_id.as_str()), winner)
            }
            ParliamentPhase::Offered { .. } => assert_eq!(winner, None),
            other => panic!("{other:?}"),
        }
    }
}

#[test]
fn parliament_seat_quotes_lock_the_offer_and_follow_territorial_changes() {
    let opening = parliament_opening(2);
    let date = opening.start_date();
    let mut world = opening.state().clone();
    let mut sim = Simulation::new(date);
    let mut events = SessionEvents::default();
    let player = SeatSyncTarget::Country("FRA".into());
    let quote = |world: &World, viewer: &SeatSyncTarget, province| {
        let reply = world.execute_query(
            viewer,
            &[],
            LedgerPolicy::Limited,
            date,
            &QueryRequest::ParliamentSeatQuote { province },
        );
        let QueryResponse::ParliamentSeatQuote(view) = reply else {
            panic!("expected a seat quote")
        };
        view
    };
    let overview = |world: &World| {
        let QueryResponse::Parliament(view) = world.execute_query(
            &player,
            &[],
            LedgerPolicy::Limited,
            date,
            &QueryRequest::Parliament,
        ) else {
            panic!("expected parliament")
        };
        view
    };
    let initial = overview(&world);
    let plan = initial.seat_plan.as_ref().unwrap();
    assert_eq!(
        (initial.seat_count, plan.required_seats, plan.missing_seats),
        (0, 1, 1)
    );
    assert_eq!(plan.assignable, [1, 2, 3]);
    let first = quote(&world, &player, 1);
    assert!(first.can_submit);
    assert_eq!(
        first.expected.as_ref(),
        Some(
            &world
                .quote_parliament_seat("FRA", 1, date, Some(&["FRA"]))
                .unwrap()
        )
    );
    assert_eq!(first.national_bribes_after, Some(false));
    let observer = quote(
        &world,
        &SeatSyncTarget::Observer {
            focus: Some("FRA".into()),
        },
        1,
    );
    assert!(observer.read_only && !observer.can_submit && observer.expected.is_none());
    assert_eq!(
        observer.absolutism_delta_milli,
        first.absolutism_delta_milli
    );
    assert_eq!(observer.national_bribes_after, first.national_bribes_after);
    assert_eq!(
        world.execute_query(
            &SeatSyncTarget::Observer { focus: None },
            &[],
            LedgerPolicy::Standard,
            date,
            &QueryRequest::ParliamentSeatQuote { province: 1 }
        ),
        QueryResponse::Error(QueryError::NoCountry)
    );
    let foreign = quote(&world, &player, 5);
    assert_eq!(
        foreign.error_code.as_deref(),
        Some("parliament.invalid_seat")
    );
    assert!(foreign.expected.is_none() && foreign.absolutism_delta_milli.is_none());
    let read = session_read(&world, &sim, Some("FRA"));
    assert_eq!(
        read.query("parliament", &Map::new()).unwrap(),
        json!(initial)
    );
    let country_args = json!({"tag": "FRA"});
    let country_args = country_args.as_object().unwrap();
    assert!(
        read.query("country", country_args)
            .unwrap()
            .get("parliament")
            .is_some()
    );
    assert!(
        session_read(&world, &sim, Some("ENG"))
            .query("country", country_args)
            .unwrap()
            .get("parliament")
            .is_none()
    );
    assert!(read.legal("parliament", country_args).is_err());
    let menu = read.legal("parliament", &Map::new()).unwrap();
    let actions = menu["actions"].as_array().unwrap();
    assert_eq!(actions.len(), 3);
    let args = actions[0]["args"].as_object().unwrap();
    assert_eq!(args["expected"], json!(first.expected));
    let kind = actions[0]["kind"].as_str().unwrap();
    for bad in [
        json!({"province": -1, "expected": first.expected}),
        json!({"province": "1", "expected": first.expected}),
        json!({"province": 1, "expected": first.expected, "cost": 0}),
    ] {
        assert_eq!(
            events
                .execute(
                    &mut world,
                    &sim,
                    Some("FRA"),
                    kind,
                    bad.as_object().unwrap()
                )
                .err()
                .unwrap()
                .code,
            "command.invalid_argument"
        );
    }
    let mut malformed = args.clone();
    malformed
        .get_mut("expected")
        .unwrap()
        .as_object_mut()
        .unwrap()
        .remove("development");
    assert_eq!(
        events
            .execute(&mut world, &sim, Some("FRA"), kind, &malformed)
            .err()
            .unwrap()
            .code,
        "command.invalid_argument"
    );
    assert_eq!(
        events
            .execute(&mut world, &sim, Some("ENG"), kind, args)
            .err()
            .unwrap()
            .code,
        "parliament.invalid_scope"
    );
    let sight = world.visibility_for(Some("FRA"));
    let frame = || SeatFrame {
        date,
        humans: &["FRA"],
        events: &[],
    };
    let (base, mut cursor) = world.extract_seat_baseline(player.clone(), &sight, frame());
    let mut mirror = world.clone();
    mirror
        .apply_authoritative_baseline(opening.state(), &base)
        .unwrap();
    events
        .execute(&mut world, &sim, Some("FRA"), kind, args)
        .unwrap();
    let delta = world.extract_seat_delta(&mut cursor, frame(), world.change_log(), None);
    mirror
        .apply_authoritative_patch(opening.state(), &delta)
        .unwrap();
    let seated = overview(&world);
    assert_eq!(seated, overview(&mirror));
    assert!(seated.revision > initial.revision);
    assert_eq!(seated.seats, [1]);
    let plan = seated.seat_plan.unwrap();
    assert_eq!(plan.missing_seats, 0);
    assert_eq!(plan.eligible, [1, 2, 3]);
    assert_eq!(plan.assignable, [2, 3]);
    assert_eq!(
        quote(&world, &player, 1).error_code.as_deref(),
        Some("parliament.already_seated")
    );
    for old in &actions[..2] {
        assert_eq!(
            events
                .execute(
                    &mut world,
                    &sim,
                    Some("FRA"),
                    kind,
                    old["args"].as_object().unwrap()
                )
                .err()
                .unwrap()
                .code,
            "parliament.stale_quote"
        );
    }
    let next = quote(&world, &player, 3);
    assert_eq!(next.national_bribes_after, Some(true));
    world
        .execute(
            Command::AssignParliamentSeat {
                country: "FRA".into(),
                province: 3,
                expected: next.expected.unwrap(),
            },
            date,
        )
        .unwrap();
    assert!(overview(&world).national_bribes_required);
    let save = SaveEnvelope {
        rules_selection: Default::default(),
        schema_version: SAVE_SCHEMA_VERSION,
        module_id: "eu4".into(),
        content_root: "mini".into(),
        debug_tainted: false,
        opening_date: date,
        game: SavedGame::capture(&world, &sim, "FRA"),
    };
    let restored = SaveCodec::decode_json(&SaveCodec::encode_json(&save).unwrap())
        .unwrap()
        .game
        .restore(opening.state())
        .unwrap()
        .world;
    assert_eq!(overview(&restored), overview(&world));
    let mut tag = Some("FRA".into());
    let mut tainted = false;
    for (command, seats) in [
        (
            DebugCommand::OwnProvince {
                province: 3,
                country: Some("ENG".into()),
                with_core: true,
            },
            vec![1],
        ),
        (
            DebugCommand::RemoveCore {
                province: 1,
                country: "FRA".into(),
            },
            vec![],
        ),
    ] {
        let mut ctx =
            DebugContext::when_enabled(true, &mut world, &mut sim, &mut tag, &mut tainted).unwrap();
        execute_debug(&mut ctx, command).unwrap();
        let after = overview(&world);
        assert_eq!(after.seats, seats);
        assert!(!after.national_bribes_required);
    }
    let final_plan = overview(&world).seat_plan.unwrap();
    assert_eq!(final_plan.eligible, [2]);
    assert_eq!(final_plan.missing_seats, 1);
}

#[test]
fn parliament_debate_quotes_follow_balances_and_commit_once() {
    use augustus_core::{DebateChangeReason, ParliamentPayment, ParliamentReward};
    let opening = parliament_opening(2);
    let mut world = opening.state().clone();
    let mut sim = Simulation::new(opening.start_date());
    sim.advance_days(&mut world, 20, None);
    let date = sim.clock().date();
    let player = SeatSyncTarget::Country("FRA".into());
    let focus = SeatSyncTarget::Observer {
        focus: Some("FRA".into()),
    };
    let view = |w: &World, target: &SeatSyncTarget, day| {
        let QueryResponse::Parliament(view) = w.execute_query_with_humans(
            target,
            &[],
            LedgerPolicy::Limited,
            day,
            Some(&["FRA"]),
            &QueryRequest::Parliament,
        ) else {
            panic!("expected parliament overview")
        };
        view
    };
    let decision = |w: &mut World, name: &str| {
        w.execute(
            Command::EnactDecision {
                country: "FRA".into(),
                decision_id: name.into(),
            },
            date,
        )
        .unwrap();
    };
    decision(&mut world, "fund");
    let offered = view(&world, &player, date);
    let ParliamentPhaseView::Offered { issues, .. } = &offered.phase else {
        panic!("{offered:?}")
    };
    assert_eq!(issues.len(), 2);
    assert!(offered.issue_quotes.iter().map(|q| &q.issue_id).eq(issues));
    let readonly = view(&world, &focus, date);
    for (own, observed) in offered.issue_quotes.iter().zip(&readonly.issue_quotes) {
        assert!(own.can_submit && own.expected.is_some(), "{own:?}");
        assert!(!observed.can_submit && observed.expected.is_none());
        assert_eq!(own.preview, observed.preview);
    }
    let menu = |w: &World, filter: Value| {
        session_read(w, &sim, Some("FRA"))
            .legal("parliament", filter.as_object().unwrap())
            .unwrap()["actions"]
            .as_array()
            .unwrap()
            .clone()
    };
    let start = menu(&world, json!({"issue_id":"quay"})).pop().unwrap();
    let mut history = SessionEvents::default();
    let mut execute = |w: &mut World, clock: &Simulation, tag, row: &Value| {
        history.execute(
            w,
            clock,
            Some(tag),
            row["kind"].as_str().unwrap(),
            row["args"].as_object().unwrap(),
        )
    };
    assert_eq!(start["kind"], "start_parliament_debate");
    assert_eq!(
        execute(&mut world, &sim, "ENG", &start).err().unwrap().code,
        "parliament.invalid_scope"
    );
    let mut mismatch = start.clone();
    mismatch["args"]["issue_id"] = json!("docks");
    assert_eq!(
        execute(&mut world, &sim, "FRA", &mismatch)
            .err()
            .unwrap()
            .code,
        "parliament.stale_quote"
    );
    execute(&mut world, &sim, "FRA", &start).unwrap();
    assert_eq!(
        execute(&mut world, &sim, "FRA", &start).err().unwrap().code,
        "parliament.stale_quote"
    );
    let live = view(&world, &player, date);
    let province = live.seats[0];
    let debate = live.debate.as_ref().unwrap();
    assert_eq!(debate.earliest, date.checked_add_months(12));
    assert_eq!(debate.pass_pct, Some(Money::ZERO));
    assert_eq!(live.debate_rules.decision_pct, Some(Money::from(100)));
    let passage = debate.if_passed_today.as_ref().unwrap();
    assert_eq!(
        passage.actual_reward,
        ParliamentReward::DipPower { amount: 7 }
    );
    let full = menu(&world, json!({"province":province,"bribe_id":"favor"}))
        .pop()
        .unwrap();
    assert_eq!(full["kind"], "concede_parliament_seat");
    assert!(menu(&world, json!({"bribe_id":"absent"})).is_empty());
    let mut invalid = full.clone();
    invalid["args"]["expected"]["extra"] = json!(1);
    assert_eq!(
        execute(&mut world, &sim, "FRA", &invalid)
            .err()
            .unwrap()
            .code,
        "command.invalid_argument"
    );
    let mut tomorrow = sim.clone();
    let mut later = world.clone();
    tomorrow.advance_days(&mut later, 1, None);
    assert_eq!(
        execute(&mut later, &tomorrow, "FRA", &full)
            .err()
            .unwrap()
            .code,
        "parliament.stale_quote"
    );
    let mut short = world.clone();
    decision(&mut short, "spend");
    let blocked = menu(&short, json!({"province":province})).pop().unwrap();
    assert_eq!(blocked["error_code"], "parliament.insufficient_prestige");
    assert!(blocked["args"].get("expected").is_none() && blocked["quote"].is_null());
    decision(&mut world, "waive");
    let discounted = view(&world, &player, date);
    assert_eq!(discounted.revision, live.revision);
    let row = &discounted.debate.as_ref().unwrap().bribes[&province];
    let preview = row.preview.as_ref().unwrap();
    assert!(preview.halved && !preview.expensive);
    assert_eq!(
        preview.payment,
        ParliamentPayment::Prestige { cost_milli: 500 }
    );
    assert_eq!(
        (
            preview.threshold_milli,
            preview.balance_before_milli,
            preview.balance_after_milli
        ),
        (10000, 10000, 9500)
    );
    let observer = view(&world, &focus, date);
    let observed = &observer.debate.as_ref().unwrap().bribes[&province];
    assert_eq!(observed.preview, row.preview);
    assert!(!observed.can_submit && observed.expected.is_none());
    let QueryResponse::Parliament(switched) = world.execute_query_with_humans(
        &focus,
        &[],
        LedgerPolicy::Limited,
        date,
        Some(&["ENG"]),
        &QueryRequest::Parliament,
    ) else {
        panic!("expected focused country")
    };
    let quoted = &switched.debate.as_ref().unwrap().bribes[&province];
    assert!(!quoted.preview.as_ref().unwrap().halved && quoted.expected.is_none());

    assert_eq!(
        execute(&mut world, &sim, "FRA", &full).err().unwrap().code,
        "parliament.stale_quote"
    );
    let pay = menu(&world, json!({})).pop().unwrap();
    assert_eq!(pay["args"]["expected"], json!(row.expected));
    let mut lost = world.clone();
    let mut tag = Some("FRA".into());
    let mut tainted = false;
    let mut clock = sim.clone();
    let mut context =
        DebugContext::when_enabled(true, &mut lost, &mut clock, &mut tag, &mut tainted).unwrap();
    execute_debug(
        &mut context,
        DebugCommand::RemoveCore {
            province,
            country: "FRA".into(),
        },
    )
    .unwrap();
    assert!(view(&lost, &player, date).debate.is_none());
    assert!(execute(&mut lost, &clock, "FRA", &pay).is_err());
    let mut failed = world.clone();
    let mut future = sim.clone();
    let mut sink = EventSink::default();
    future.advance_days_with_events(&mut failed, 365, None, Some(&mut sink));
    assert!(sink.drain().any(|e| matches!(
        e.kind,
        EventKind::ParliamentDebateChanged {
            reason: DebateChangeReason::Failed,
            ..
        }
    )));
    assert!(
        view(&failed, &player, future.clock().date())
            .debate
            .is_none()
    );
    let before = world.country("FRA").unwrap().monarch_power.dip;
    execute(&mut world, &sim, "FRA", &pay).unwrap();
    assert_eq!(
        execute(&mut world, &sim, "FRA", &pay).err().unwrap().code,
        "parliament.stale_quote"
    );
    assert_eq!(world.country("FRA").unwrap().monarch_power.dip, before + 7);
    let passed = view(&world, &player, date);
    assert_eq!(passed.prestige_milli, 9500);
    assert!(
        matches!(passed.phase, ParliamentPhaseView::Enacted { until, .. } if until==passage.until)
    );
    assert!(passed.debate.is_none());
    assert_eq!(
        view(&world, &player, passage.until).phase,
        ParliamentPhaseView::Idle
    );
}

#[test]
fn parliament_query_preserves_private_draw_votes_and_exclusive_expiry() {
    use augustus_core::{ParliamentPhase, ParliamentState, SeatVote};
    let opening = parliament_opening(4);
    let world = opening.state();
    let date = opening.start_date();
    let sight = world.visibility_for(Some("FRA"));
    let player = SeatSyncTarget::Country("FRA".into());
    let (mut base, _) = world.extract_seat_baseline(
        player.clone(),
        &sight,
        SeatFrame {
            date,
            humans: &["FRA"],
            events: &[],
        },
    );
    let mut restore = |revision, phase| {
        base.initial.own.as_mut().unwrap().parliament = Some(ParliamentState {
            revision,
            seats: [1, 2, 3].into(),
            phase,
        });
        let mut mirror = world.clone();
        mirror.apply_authoritative_baseline(world, &base).unwrap();
        mirror
    };
    let read = |mirror: &World, viewer: &SeatSyncTarget, at| {
        let response = mirror.execute_query(
            viewer,
            &sight,
            LedgerPolicy::Limited,
            at,
            &QueryRequest::Parliament,
        );
        let QueryResponse::Parliament(view) = response else {
            panic!("expected parliament view")
        };
        view
    };
    let issues = vec!["quay".to_owned(), "docks".to_owned()];
    let offered = restore(
        1,
        ParliamentPhase::Offered {
            drawn_on: date,
            issues: issues.clone(),
        },
    );
    let view = read(&offered, &player, date);
    assert_eq!(view.seats, [1, 2, 3]);
    assert_eq!(
        view.phase,
        ParliamentPhaseView::Offered {
            drawn_on: date,
            issues
        }
    );
    let votes: std::collections::BTreeMap<_, _> = [
        (
            1,
            SeatVote::Opposed {
                bribe_id: Some("favor".into()),
            },
        ),
        (2, SeatVote::Backing),
        (3, SeatVote::Opposed { bribe_id: None }),
    ]
    .into();
    let debate = restore(
        2,
        ParliamentPhase::Debating {
            issue_id: "quay".into(),
            started_on: date,
            votes: votes.clone(),
        },
    );
    let focus = |tag: &str| SeatSyncTarget::Observer {
        focus: Some(tag.into()),
    };
    let observer = read(&debate, &focus("FRA"), date);
    assert_eq!(observer.revision, 2);
    let bribes = &observer.debate.as_ref().unwrap().bribes;
    assert_eq!(bribes.keys().copied().collect::<Vec<_>>(), [1]);
    assert_eq!(
        bribes[&1].error_code.as_deref(),
        Some("parliament.insufficient_prestige")
    );
    assert!(observer.read_only && !observer.can_submit);
    assert_eq!(
        observer.phase,
        ParliamentPhaseView::Debating {
            issue_id: "quay".into(),
            started_on: date,
            backing_count: 1,
            votes,
        }
    );
    assert_eq!(observer.phase, read(&debate, &player, date).phase);
    assert!(
        !serde_json::to_string(&observer)
            .unwrap()
            .contains("\"expected\"")
    );
    let other = read(&debate, &focus("ENG"), date);
    assert!(other.seats.is_empty());
    assert_eq!(other.phase, ParliamentPhaseView::Idle);
    assert_eq!(other.revision, 0);

    let until = GameDate::new(date.year() + 1, date.month(), date.day()).unwrap();
    let enacted = restore(
        3,
        ParliamentPhase::Enacted {
            issue_id: "quay".into(),
            passed_on: date,
            until,
        },
    );
    let ParliamentPhaseView::Enacted {
        issue_id,
        passed_on,
        until: end,
        modifiers,
    } = read(&enacted, &player, date).phase
    else {
        panic!("expected active motion")
    };
    assert_eq!(issue_id, "quay");
    assert_eq!((passed_on, end), (date, until));
    assert_eq!(modifiers.len(), 1);
    assert_eq!(modifiers[0].amount, Some(Money::new(-8, 2)));
    assert_eq!(
        read(&enacted, &player, until).phase,
        ParliamentPhaseView::Idle
    );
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

static MECHANIC_OPENING: LazyLock<OpeningWorld> = LazyLock::new(wp5_opening);

fn wp5_opening() -> OpeningWorld {
    let overlay = tempdir().unwrap();
    wp5_opening_with_overlay(overlay.path())
}

fn wp5_world() -> (World, Simulation, GameDate) {
    let start = MECHANIC_OPENING.start_date();
    let mut world = MECHANIC_OPENING.state().clone();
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
        Self::spawn_with(&["mcp"])
    }

    fn spawn_debug() -> Self {
        Self::spawn_with(&["mcp", "--enable-debug"])
    }

    fn spawn_with(args: &[&str]) -> Self {
        use std::process::{Command as ProcessCommand, Stdio};
        let exe = env!("CARGO_BIN_EXE_augustus");
        let mut child = ProcessCommand::new(exe)
            .args(args)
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

fn write_colonial_nation_mod(root: &Path) {
    let write = |relative: &str, text: &str| {
        let file = root.join(relative);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    };
    write(
        "common/defines/00_colonial_fixture.lua",
        "NDefines.NCountry.MAX_CROWN_COLONIES = 1\n",
    );
    write(
        "common/colonial_regions/00_colonial_fixture.txt",
        "valley = {\n    color = { 10 20 30 }\n    provinces = { 1 3 }\n}\n",
    );
}

fn initialize_mcp_client(client: &mut McpClient, name: &str) {
    let initialized = client.request(
        "initialize",
        json!({
            "protocolVersion": "2025-06-18",
            "capabilities": {},
            "clientInfo": {"name": name, "version": "1.0"}
        }),
    );
    assert!(initialized.get("protocolVersion").is_some());
    client.notify("notifications/initialized", json!({}));
}

#[test]
fn session_load_reuses_opening_content_after_dynamic_colonial_nation() {
    let directory = tempdir().unwrap();
    write_colonial_nation_mod(&directory.path().join("mod"));
    let manifest = directory.path().join("overlays.json");
    fs::write(
        &manifest,
        serde_json::to_vec(&json!([{
            "id": "mod:colonial_reload_fixture",
            "kind": "mod",
            "root": "mod",
            "replace_paths": []
        }]))
        .unwrap(),
    )
    .unwrap();
    let base_save = directory.path().join("base.json");
    let after_save = directory.path().join("after.json");
    let resumed_save = directory.path().join("resumed.json");

    let mut client = McpClient::spawn();
    initialize_mcp_client(&mut client, "colonial-reload-test");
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
    let opening = client.call("observe_summary", json!({}));
    assert_eq!(opening["ok"], true, "{opening}");
    assert!(
        opening["data"]["colonial_nations"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    let saved_base = client.call("session_save", json!({"path": base_save}));
    assert_eq!(saved_base["ok"], true, "{saved_base}");

    // Let the monthly colony scan found the first dynamic colonial nation.
    let advanced = client.call("advance", json!({"days": 60, "stop_on": []}));
    assert_eq!(advanced["ok"], true, "{advanced}");
    let after = client.call("observe_summary", json!({}));
    assert_eq!(after["ok"], true, "{after}");
    let colonies = after["data"]["colonial_nations"].as_array().unwrap();
    assert_eq!(colonies.len(), 1, "{after}");
    assert_eq!(colonies[0]["tag"], "C00");
    assert_eq!(colonies[0]["parent_tag"], "FRA");
    assert_eq!(colonies[0]["region"], "valley");
    let saved_after = client.call("session_save", json!({"path": after_save}));
    assert_eq!(saved_after["ok"], true, "{saved_after}");

    let incompatible = directory.path().join("incompatible.json");
    for version in [
        13,
        augustus_core::SAVE_SCHEMA_VERSION - 1,
        augustus_core::SAVE_SCHEMA_VERSION + 1,
    ] {
        let bytes = serde_json::to_vec(&json!({"schema_version":version})).unwrap();
        fs::write(&incompatible, &bytes).unwrap();
        let rejected = client.call("session_load", json!({"path": incompatible}));
        assert_eq!(
            rejected["code"], "save.unsupported_schema_version",
            "{rejected}"
        );
        assert_eq!(
            client.call("observe_summary", json!({}))["data"],
            after["data"]
        );
        assert!(augustus_cli::read_headless_save(&incompatible, true).is_err());
        assert_eq!(fs::read(&incompatible).unwrap(), bytes);
    }

    // The live world now contains the dynamic country; loading either save in
    // the same session must still use the immutable opening content.
    let loaded_base = client.call("session_load", json!({"path": base_save}));
    assert_eq!(loaded_base["ok"], true, "{loaded_base}");
    let restored_base = client.call("observe_summary", json!({}));
    assert_eq!(restored_base["ok"], true, "{restored_base}");
    assert_eq!(
        restored_base["data"]["session"]["clock"]["date"],
        "1444.11.11"
    );
    assert!(
        restored_base["data"]["colonial_nations"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        restored_base["data"]["annexations"],
        opening["data"]["annexations"]
    );
    let replayed = client.call("advance", json!({"days": 60, "stop_on": []}));
    assert_eq!(replayed["ok"], true, "{replayed}");
    let saved_resumed = client.call("session_save", json!({"path": resumed_save}));
    assert_eq!(saved_resumed["ok"], true, "{saved_resumed}");
    assert_eq!(
        fs::read(&resumed_save).unwrap(),
        fs::read(&after_save).unwrap(),
        "resuming the base save must reproduce the same post-formation state"
    );

    let loaded_after = client.call("session_load", json!({"path": after_save}));
    assert_eq!(loaded_after["ok"], true, "{loaded_after}");
    let restored_after = client.call("observe_summary", json!({}));
    assert_eq!(restored_after["ok"], true, "{restored_after}");
    assert_eq!(
        restored_after["data"]["session"]["clock"],
        after["data"]["session"]["clock"]
    );
    assert_eq!(
        restored_after["data"]["colonial_nations"],
        after["data"]["colonial_nations"]
    );
    let loaded_again = client.call("session_load", json!({"path": base_save}));
    assert_eq!(loaded_again["ok"], true, "{loaded_again}");
    let loaded_after_again = client.call("session_load", json!({"path": after_save}));
    assert_eq!(loaded_after_again["ok"], true, "{loaded_after_again}");

    // A session whose own content lacks the colonial region must still reject
    // the save as incompatible instead of accepting it.
    let mut plain = McpClient::spawn();
    initialize_mcp_client(&mut plain, "plain-content-test");
    let plain_start = plain.call(
        "session_start",
        json!({
            "mode": "headless",
            "game_dir": ROOT,
            "country": "FRA"
        }),
    );
    assert_eq!(plain_start["ok"], true, "{plain_start}");
    let rejected = plain.call("session_load", json!({"path": after_save}));
    assert_eq!(rejected["ok"], false, "{rejected}");
    assert_eq!(rejected["code"], "save.incompatible_content");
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

    for scope in ["mercenaries", "admirals"] {
        let view = client.call("query_state", json!({"kind":scope}));
        let legal = client.call("legal_actions", json!({"scope":scope}));
        assert_eq!(view["ok"], true, "{view}");
        assert_eq!(legal["ok"], true, "{legal}");
        assert_eq!(view["data"]["actions"], legal["data"]["actions"]);
        if scope == "admirals" {
            assert_eq!(legal["data"]["actions"][0]["kind"], "recruit_admiral");
        }
    }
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
    effect = { land_morale = 0.1 naval_morale = 0.1 unknown_fervor_effect = -0.05 }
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
            && gap.key.as_deref() == Some("unknown_fervor_effect")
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

const POLICY_FIXTURE_DEFINES: &str = r#"
NDefines.NCountry.MAX_ACTIVE_POLICIES = 5
NDefines.NCountry.MINIMUM_POLICY_TIME = 1
NDefines.NCountry.POLICY_COST = 1
NDefines.NCountry.BASE_POSSIBLE_POLICIES = 3
NDefines.NCountry.BASE_FREE_POLICIES = 1
NDefines.NCountry.FREE_POLICIES_PER_CATEGORY = 1
NDefines.NCountry.PS_BUY_IDEA = 400
"#;

const POLICY_ALTERNATIVE_FREE_DEFINES: &str = r#"
NDefines.NCountry.MAX_ACTIVE_POLICIES = 5
NDefines.NCountry.MINIMUM_POLICY_TIME = 1
NDefines.NCountry.POLICY_COST = 1
NDefines.NCountry.BASE_POSSIBLE_POLICIES = 3
NDefines.NCountry.FREE_POLICIES_PER_CATEGORY = 1
NDefines.NCountry.PS_BUY_IDEA = 400
"#;

const POLICY_BAD_DEFINES: &str = r#"
NDefines.NCountry.MAX_ACTIVE_POLICIES = 5
NDefines.NCountry.MINIMUM_POLICY_TIME = 1
NDefines.NCountry.POLICY_COST = 1.5
NDefines.NCountry.BASE_POSSIBLE_POLICIES = 3
NDefines.NCountry.BASE_FREE_POLICIES = 1
NDefines.NCountry.PS_BUY_IDEA = 400
"#;

const POLICY_OVERFLOW_DEFINES: &str = r#"
NDefines.NCountry.MAX_ACTIVE_POLICIES = 5
NDefines.NCountry.MINIMUM_POLICY_TIME = 400000000
NDefines.NCountry.POLICY_COST = 1
NDefines.NCountry.BASE_POSSIBLE_POLICIES = 3
NDefines.NCountry.BASE_FREE_POLICIES = 1
NDefines.NCountry.PS_BUY_IDEA = 400
"#;

const POLICY_FIXTURE_IDEAS: &str = r#"
trade_ideas = {
    category = DIP
    trade_idea = { trade_efficiency = 0.05 }
}
economic_ideas = {
    category = ADM
    economic_idea = { global_tax_modifier = 0.05 }
}
quality_ideas = {
    category = MIL
    quality_idea = { discipline = 0.05 }
}
"#;

const POLICY_FIXTURE_TECH: &str = "technology = { year = 1444 allowed_idea_groups = 4 }\n";
const POLICY_FIXTURE_TECH_MIL: &str = r#"technology = {
    year = 1444
    allowed_idea_groups = 4
    land_morale = 3
    enable = belt_foot
    enable = belt_horse
}
"#;

const POLICY_FIXTURE_DECLARATIONS: &str = r#"
first_tax_act = {
    monarch_power = ADM
    potential = {
        has_idea_group = trade_ideas
        has_idea_group = economic_ideas
    }
    allow = {
        full_idea_group = trade_ideas
        full_idea_group = economic_ideas
    }
    global_tax_modifier = 0.15
    global_autonomy = -0.05
    effect = {}
    removed_effect = {}
    ai_will_do = { factor = 1 }
}
first_monopoly_act = {
    monarch_power = ADM
    potential = {
        has_idea_group = trade_ideas
        has_idea_group = economic_ideas
    }
    allow = {
        full_idea_group = trade_ideas
        full_idea_group = economic_ideas
    }
    production_efficiency = 0.1
    same_culture_advisor_cost = -0.175
    trade_efficiency = 0.1
    effect = {}
    removed_effect = {}
    ai_will_do = { factor = 1 }
}
adm_extra_a = {
    monarch_power = ADM
    potential = {
        has_idea_group = trade_ideas
        has_idea_group = economic_ideas
    }
    allow = {
        full_idea_group = trade_ideas
        full_idea_group = economic_ideas
    }
    discipline = 0.05
    effect = {}
    removed_effect = {}
    ai_will_do = { factor = 1 }
}
adm_extra_b = {
    monarch_power = ADM
    potential = {
        has_idea_group = trade_ideas
        has_idea_group = economic_ideas
    }
    allow = {
        full_idea_group = trade_ideas
        full_idea_group = economic_ideas
    }
    infantry_power = 0.1
    effect = {}
    removed_effect = {}
    ai_will_do = { factor = 1 }
}
first_dip_act = {
    monarch_power = DIP
    potential = {
        has_idea_group = trade_ideas
        has_idea_group = economic_ideas
    }
    allow = {
        full_idea_group = trade_ideas
        full_idea_group = economic_ideas
    }
    trade_efficiency = 0.1
    effect = {}
    removed_effect = {}
    ai_will_do = { factor = 1 }
}
second_dip_act = {
    monarch_power = DIP
    potential = {
        has_idea_group = trade_ideas
        has_idea_group = economic_ideas
    }
    allow = {
        full_idea_group = trade_ideas
        full_idea_group = economic_ideas
    }
    global_trade_goods_size_modifier = 0.1
    effect = {}
    removed_effect = {}
    ai_will_do = { factor = 1 }
}
first_mil_act = {
    monarch_power = MIL
    potential = {
        has_idea_group = trade_ideas
        has_idea_group = economic_ideas
    }
    allow = {
        full_idea_group = trade_ideas
        full_idea_group = economic_ideas
    }
    artillery_power = 0.1
    effect = {}
    removed_effect = {}
    ai_will_do = { factor = 1 }
}
quality_gate_act = {
    monarch_power = DIP
    potential = {
        has_idea_group = quality_ideas
        has_idea_group = economic_ideas
    }
    allow = {
        full_idea_group = quality_ideas
        full_idea_group = economic_ideas
    }
    trade_efficiency = 0.1
    effect = {}
    removed_effect = {}
    ai_will_do = { factor = 1 }
}
broken_effect_policy = {
    monarch_power = MIL
    potential = { always = yes }
    allow = { always = yes }
    discipline = 0.05
    effect = { add_stability = 1 }
    removed_effect = {}
    ai_will_do = { factor = 1 }
}
unmapped_policy_act = {
    monarch_power = ADM
    potential = { always = yes }
    allow = { always = yes }
    same_culture_advisor_cost = -0.1
    mil_advisor_cost = -0.1
    effect = {}
    removed_effect = {}
    ai_will_do = { factor = 1 }
}
disabled_missing_power = {
    potential = { always = yes }
    allow = { always = yes }
    global_tax_modifier = 0.1
    effect = {}
    removed_effect = {}
    ai_will_do = { factor = 1 }
}
"#;

fn write_policy_mod(root: &Path) {
    let write = |relative: &str, text: &str| {
        let file = root.join(relative);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    };
    write("common/defines/policy_fixture.lua", POLICY_FIXTURE_DEFINES);
    write("common/ideas/policy_fixture.txt", POLICY_FIXTURE_IDEAS);
    write("common/technologies/adm.txt", POLICY_FIXTURE_TECH);
    write("common/technologies/dip.txt", POLICY_FIXTURE_TECH);
    write("common/technologies/mil.txt", POLICY_FIXTURE_TECH_MIL);
    write(
        "common/policies/policy_fixture.txt",
        POLICY_FIXTURE_DECLARATIONS,
    );
}

fn policy_opening_with_defines(defines: &str) -> OpeningWorld {
    let overlay = tempdir().unwrap();
    write_policy_mod(overlay.path());
    fs::write(
        overlay.path().join("common/defines/policy_fixture.lua"),
        defines,
    )
    .unwrap();
    let mut layers = ContentStack::single_base(ROOT).layers().to_vec();
    layers.push(ContentLayer {
        id: "mod:policy_query_fixture".into(),
        kind: LayerKind::Mod,
        source: MountSource::Directory(overlay.path().to_owned()),
        replace_paths: vec![],
    });
    OpeningWorld::load_from_stack(&ContentStack::from_layers(layers)).unwrap()
}

static POLICY_OPENING: LazyLock<OpeningWorld> = LazyLock::new(policy_opening);

fn policy_opening() -> OpeningWorld {
    policy_opening_with_defines(POLICY_FIXTURE_DEFINES)
}

fn policy_world() -> (World, Simulation, GameDate) {
    let start = POLICY_OPENING.start_date();
    (
        POLICY_OPENING.state().clone(),
        Simulation::new(start),
        start,
    )
}

fn grant_country_power(
    world: &mut World,
    simulation: &mut Simulation,
    player: &str,
    kind: MonarchPowerKind,
    amount: i32,
) {
    let mut player_slot = Some(player.to_owned());
    let mut tainted = false;
    let outcome = {
        let mut ctx =
            DebugContext::when_enabled(true, world, simulation, &mut player_slot, &mut tainted)
                .unwrap();
        execute_debug(
            &mut ctx,
            DebugCommand::AddPower {
                country: Some(player.to_owned()),
                kind,
                amount,
            },
        )
        .unwrap()
    };
    assert!(matches!(outcome, DebugOutcome::Applied));
}

fn set_country_power(
    world: &mut World,
    simulation: &mut Simulation,
    player: &str,
    kind: MonarchPowerKind,
    target: u32,
) {
    let pool = &world.country(player).unwrap().monarch_power;
    let current = match kind {
        MonarchPowerKind::Adm => pool.adm,
        MonarchPowerKind::Dip => pool.dip,
        MonarchPowerKind::Mil => pool.mil,
    };
    let delta = i64::from(target) - i64::from(current);
    if delta != 0 {
        grant_country_power(
            world,
            simulation,
            player,
            kind,
            i32::try_from(delta).unwrap(),
        );
    }
}

fn protocol_command(
    world: &mut World,
    simulation: &Simulation,
    player: Option<&str>,
    kind: &str,
    args: &Map<String, Value>,
) -> (String, String) {
    let error = SessionEvents::default()
        .execute(world, simulation, player, kind, args)
        .err()
        .unwrap_or_else(|| panic!("expected {kind} to be rejected"));
    (error.code.to_owned(), error.message)
}

fn select_idea_group(world: &mut World, simulation: &Simulation, tag: &str, group: &str) {
    let args = Map::from_iter([("group".to_owned(), json!(group))]);
    SessionEvents::default()
        .execute(world, simulation, Some(tag), "select_idea_group", &args)
        .unwrap();
}

fn buy_idea(world: &mut World, simulation: &Simulation, tag: &str, group: &str, idea: &str) {
    let cost = world.idea_cost(tag);
    let args = Map::from_iter([
        ("group".to_owned(), json!(group)),
        ("idea".to_owned(), json!(idea)),
        ("quoted_cost".to_owned(), json!(cost)),
    ]);
    SessionEvents::default()
        .execute(world, simulation, Some(tag), "buy_idea", &args)
        .unwrap();
}

fn complete_policy_groups(world: &mut World, simulation: &mut Simulation, tag: &str) {
    grant_country_power(world, simulation, tag, MonarchPowerKind::Adm, 999);
    grant_country_power(world, simulation, tag, MonarchPowerKind::Dip, 999);
    grant_country_power(world, simulation, tag, MonarchPowerKind::Mil, 999);
    select_idea_group(world, simulation, tag, "trade_ideas");
    select_idea_group(world, simulation, tag, "economic_ideas");
    buy_idea(world, simulation, tag, "trade_ideas", "trade_idea");
    buy_idea(world, simulation, tag, "economic_ideas", "economic_idea");
}

fn policy_view(session: &SessionRead<'_>) -> PoliciesView {
    serde_json::from_value(session.query("policies", &Map::new()).unwrap()).unwrap()
}

fn policy_entry<'a>(view: &'a PoliciesView, id: &str) -> &'a augustus_core::PolicyEntryView {
    view.policies
        .iter()
        .find(|policy| policy.id == id)
        .unwrap_or_else(|| panic!("missing policy {id}"))
}

fn legal_policy_action(menu: &Value, policy_id: &str, active: bool) -> Value {
    menu["actions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|action| {
            action["args"]["policy_id"] == policy_id && action["args"]["active"] == active
        })
        .unwrap_or_else(|| panic!("missing legal policy action {policy_id} active={active}"))
        .clone()
}

#[test]
fn policies_query_projects_capacity_quotes_and_isolates_seats() {
    let (mut world, mut simulation, start) = policy_world();
    complete_policy_groups(&mut world, &mut simulation, "FRA");
    let enable_quote = world.quote_policy("FRA", "first_monopoly_act", true, start, Some(&["FRA"]));
    assert!(enable_quote.available, "{:?}", enable_quote.block);
    let enable_args = Map::from_iter([
        ("policy_id".to_owned(), json!("first_monopoly_act")),
        ("active".to_owned(), json!(true)),
        (
            "expected".to_owned(),
            json!(enable_quote.expected.clone().unwrap()),
        ),
    ]);
    SessionEvents::default()
        .execute(
            &mut world,
            &simulation,
            Some("FRA"),
            "set_policy",
            &enable_args,
        )
        .unwrap();
    world.take_change_log();

    let before_save = serde_json::to_value(SavedGame::capture(&world, &simulation, "FRA")).unwrap();
    let before_date = simulation.clock().date();
    let before_policy_revision = world.country("FRA").unwrap().policies().revision();
    let before_change_revision = world.change_log().revision;
    let session = session_read(&world, &simulation, Some("FRA"));
    let view = policy_view(&session);
    let after_save = serde_json::to_value(SavedGame::capture(&world, &simulation, "FRA")).unwrap();
    assert_eq!(
        before_save, after_save,
        "policy query must not mutate world"
    );
    assert_eq!(world.change_log().revision, before_change_revision);
    assert!(world.change_log().domains.is_empty());
    assert_eq!(simulation.clock().date(), before_date);
    assert_eq!(
        world.country("FRA").unwrap().policies().revision(),
        before_policy_revision
    );

    assert_eq!(view.country, "FRA");
    assert_eq!(view.as_of, start);
    assert_eq!(view.revision, 1);
    assert_eq!(view.status, PolicyStatus::Active);
    assert_eq!(view.block, None);
    assert!(!view.read_only);
    assert!(view.can_submit);

    let capacity = view.capacity.as_ref().expect("policy capacity");
    assert_eq!(Some(capacity.clone()), world.policy_capacity("FRA").ok());
    assert_eq!(capacity.base_possible, 3);
    assert_eq!(capacity.base_free, 1);
    assert_eq!(capacity.free_base_source, PolicyFreeBaseSource::BaseFree);
    assert_eq!(capacity.alternative_free, Some(1));
    assert_eq!(capacity.total_limit, 5);
    assert_eq!(capacity.monthly_cost, 1);
    assert_eq!(capacity.minimum_years, 1);
    assert_eq!(capacity.total_used, 1);
    let adm = capacity.kind(MonarchPowerKind::Adm);
    assert_eq!((adm.limit, adm.free, adm.used), (3, 1, 1));
    assert_eq!((adm.free_used, adm.paid_used, adm.monthly_due), (1, 0, 0));
    let dip = capacity.kind(MonarchPowerKind::Dip);
    assert_eq!((dip.used, dip.free_used, dip.paid_used), (0, 0, 0));
    let mil = capacity.kind(MonarchPowerKind::Mil);
    assert_eq!((mil.used, mil.free_used, mil.paid_used), (0, 0, 0));

    let monthly = view.monthly.as_ref().expect("monthly policy plan");
    assert_eq!(
        Some(monthly.clone()),
        world.policy_monthly_breakdown("FRA", start).ok()
    );
    assert_eq!(monthly.raw_monthly_total, 0);
    assert_eq!(monthly.charge_total, 0);
    assert!(monthly.planned_stops.is_empty());
    let adm_plan = monthly.kind(MonarchPowerKind::Adm);
    assert_eq!(adm_plan.items.len(), 1);
    assert_eq!(adm_plan.items[0].policy_id, "first_monopoly_act");
    assert!(adm_plan.items[0].free);
    assert!(adm_plan.items[0].kept);
    assert_eq!(adm_plan.items[0].charged, 0);
    assert_eq!(adm_plan.charge, 0);

    let ids: Vec<_> = view
        .policies
        .iter()
        .map(|policy| policy.id.as_str())
        .collect();
    assert_eq!(
        ids,
        [
            "adm_extra_a",
            "adm_extra_b",
            "first_dip_act",
            "first_mil_act",
            "first_monopoly_act",
            "first_tax_act",
            "second_dip_act",
        ]
    );
    assert!(!view.policies.iter().any(|policy| {
        matches!(
            policy.id.as_str(),
            "quality_gate_act"
                | "broken_effect_policy"
                | "unmapped_policy_act"
                | "disabled_missing_power"
        )
    }));
    let own_entry = policy_entry(&view, "first_monopoly_act");
    assert!(own_entry.active);
    assert!(own_entry.executable);
    assert!(own_entry.supported);
    assert_eq!(own_entry.power, Some(MonarchPowerKind::Adm));
    assert_eq!(own_entry.started_on, Some(start));
    assert_eq!(own_entry.earliest_revoke_on, start.checked_add_months(12));
    assert!(own_entry.gaps.is_empty());
    assert!(own_entry.modifiers.iter().any(|m| m.consumer()
        == Some(augustus_core::PolicyConsumer::SameCultureAdvisorCost)
        && m.value == Some(augustus_core::ModifierValue::Permille(-175))));
    assert_eq!(own_entry.enable.block, Some(PolicyBlock::AlreadyActive));
    assert_eq!(
        own_entry.enable.error_code.as_deref(),
        Some("policy.already_active")
    );
    assert!(!own_entry.enable.available);
    assert!(!own_entry.enable.can_submit);
    assert_eq!(own_entry.disable.block, Some(PolicyBlock::Locked));
    assert_eq!(
        own_entry.disable.error_code.as_deref(),
        Some("policy.locked")
    );
    assert!(!own_entry.disable.available);
    assert_eq!(
        own_entry.enable.quote,
        world.quote_policy("FRA", "first_monopoly_act", true, start, Some(&["FRA"]))
    );
    assert_eq!(
        own_entry.disable.quote,
        world.quote_policy("FRA", "first_monopoly_act", false, start, Some(&["FRA"]))
    );

    let candidate = policy_entry(&view, "first_tax_act");
    assert!(!candidate.active);
    assert!(candidate.executable);
    assert_eq!(candidate.started_on, None);
    assert_eq!(candidate.earliest_revoke_on, None);
    assert!(candidate.enable.available);
    assert!(candidate.enable.can_submit);
    assert_eq!(candidate.enable.block, None);
    assert_eq!(
        candidate.enable.quote,
        world.quote_policy("FRA", "first_tax_act", true, start, Some(&["FRA"]))
    );
    assert_eq!(candidate.enable.expected, candidate.enable.quote.expected);
    assert_eq!(candidate.disable.block, Some(PolicyBlock::NotActive));
    assert_eq!(
        candidate.disable.error_code.as_deref(),
        Some("policy.not_active")
    );
    assert!(!candidate.disable.available);

    let rules = &world.script_catalog().policy_rules;
    assert_eq!(view.catalog.definitions, rules.definitions.len());
    assert_eq!(view.catalog.disabled, rules.disabled.len());
    assert_eq!(
        view.catalog.executable,
        rules
            .definitions
            .values()
            .filter(|definition| definition.is_executable())
            .count()
    );
    assert_eq!(
        view.catalog.supported,
        rules
            .definitions
            .values()
            .filter(|definition| definition.is_supported())
            .count()
    );
    assert!(
        view.catalog
            .gaps
            .iter()
            .any(|gap| gap.code == PolicySupportGapCode::UnsupportedEffect)
    );
    assert!(view.catalog.gaps.iter().any(|gap| {
        matches!(
            gap.code,
            PolicySupportGapCode::UnsupportedModifier | PolicySupportGapCode::MissingConsumer
        )
    }));
    let raw_view = serde_json::to_string(&view).unwrap();
    assert!(!raw_view.contains("broken_effect_policy"));
    assert!(!raw_view.contains("unmapped_policy_act"));
    assert!(!raw_view.contains("disabled_missing_power"));
    assert!(!raw_view.contains("quality_gate_act"));
    assert!(!raw_view.contains(ROOT));

    // 逐 ID 调试过滤：不可见、不可执行与缺失必需字段的声明仅在显式过滤时出现。
    let filtered = |policy_id: &str| {
        build_policies(&world, "FRA", start, Some(&["FRA"]), false, Some(policy_id))
    };
    let invisible = filtered("quality_gate_act");
    assert_eq!(invisible.policies.len(), 1);
    let invisible_row = &invisible.policies[0];
    assert_eq!(invisible_row.id, "quality_gate_act");
    assert!(!invisible_row.active);
    assert!(invisible_row.executable);
    assert_eq!(invisible_row.enable.block, Some(PolicyBlock::NotVisible));
    assert_eq!(
        invisible_row.enable.error_code.as_deref(),
        Some("policy.not_visible")
    );
    assert!(!invisible_row.enable.available);

    let broken = filtered("broken_effect_policy");
    assert_eq!(broken.policies.len(), 1);
    let broken_row = &broken.policies[0];
    assert!(!broken_row.executable);
    assert!(broken_row.gaps.iter().any(|gap| {
        gap.code == PolicySupportGapCode::UnsupportedEffect && gap.id == "broken_effect_policy"
    }));
    assert_eq!(broken_row.enable.block, Some(PolicyBlock::Unsupported));
    assert!(broken_row.enable.expected.is_none());
    assert_eq!(broken_row.enable.quote.expected, None);

    let disabled = filtered("disabled_missing_power");
    assert_eq!(disabled.policies.len(), 1);
    let disabled_row = &disabled.policies[0];
    assert_eq!(disabled_row.power, None);
    assert!(!disabled_row.executable);
    assert_eq!(disabled_row.missing_fields, ["monarch_power"]);
    assert!(!disabled_row.gaps.is_empty());
    assert_eq!(disabled_row.enable.block, Some(PolicyBlock::Unsupported));

    let ghost = filtered("ghost_policy");
    assert_eq!(ghost.policies.len(), 1);
    let ghost_row = &ghost.policies[0];
    assert_eq!(ghost_row.power, None);
    assert!(!ghost_row.executable);
    assert_eq!(ghost_row.enable.block, Some(PolicyBlock::Unknown));
    assert_eq!(
        ghost_row.enable.error_code.as_deref(),
        Some("policy.unknown")
    );
    assert_eq!(ghost_row.disable.block, Some(PolicyBlock::Unknown));
    assert!(ghost_row.enable.expected.is_none());
    assert!(ghost_row.enable.quote.expected.is_none());
    assert!(!ghost_row.enable.available);

    // 核心 Query 与调试查询同源；受限账本不削弱本国；观察焦点只读且去掉 expected。
    let request = QueryRequest::Policies;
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
    let QueryResponse::Policies(core_view) = response else {
        panic!("expected policies view");
    };
    assert_eq!(*core_view, view);
    let QueryResponse::Policies(limited_view) = world.execute_query(
        &SeatSyncTarget::Country("FRA".into()),
        &[],
        LedgerPolicy::Limited,
        start,
        &request,
    ) else {
        panic!("expected limited policies view");
    };
    assert_eq!(*limited_view, view);

    let QueryResponse::Policies(observer_view) = world.execute_query(
        &SeatSyncTarget::Observer {
            focus: Some("FRA".into()),
        },
        &[],
        LedgerPolicy::Standard,
        start,
        &request,
    ) else {
        panic!("expected observer policies view");
    };
    assert!(observer_view.read_only);
    assert!(!observer_view.can_submit);
    assert_eq!(observer_view.country, "FRA");
    assert_eq!(observer_view.revision, view.revision);
    assert_eq!(observer_view.status, view.status);
    assert_eq!(observer_view.capacity, view.capacity);
    assert_eq!(observer_view.monthly, view.monthly);
    assert_eq!(observer_view.catalog, view.catalog);
    assert_eq!(observer_view.policies.len(), view.policies.len());
    for (own, observed) in view.policies.iter().zip(&observer_view.policies) {
        assert_eq!(own.id, observed.id);
        assert_eq!(own.active, observed.active);
        assert_eq!(own.started_on, observed.started_on);
        assert_eq!(own.earliest_revoke_on, observed.earliest_revoke_on);
        assert_eq!(own.gaps, observed.gaps);
        for (own_action, observed_action) in [
            (&own.enable, &observed.enable),
            (&own.disable, &observed.disable),
        ] {
            assert_eq!(own_action.available, observed_action.available);
            assert_eq!(own_action.block, observed_action.block);
            assert_eq!(own_action.error_code, observed_action.error_code);
            assert!(!observed_action.can_submit);
            assert!(observed_action.expected.is_none());
            assert!(observed_action.quote.expected.is_none());
            let mut expected_quote = own_action.quote.clone();
            expected_quote.expected = None;
            assert_eq!(observed_action.quote, expected_quote);
        }
    }
    assert!(
        !serde_json::to_string(&*observer_view)
            .unwrap()
            .contains("\"expected\":{")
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
    assert_eq!(
        world.execute_query(
            &SeatSyncTarget::Observer {
                focus: Some("ZZZ".into())
            },
            &[],
            LedgerPolicy::Standard,
            start,
            &request,
        ),
        QueryResponse::Error(QueryError::NoCountry)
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
    let QueryResponse::Policies(eng_view) = world.execute_query(
        &SeatSyncTarget::Country("ENG".into()),
        &[],
        LedgerPolicy::Standard,
        start,
        &request,
    ) else {
        panic!("expected ENG policies view");
    };
    assert_eq!(eng_view.country, "ENG");
    assert_eq!(eng_view.revision, 0);
    assert!(eng_view.policies.is_empty());
    assert!(
        !serde_json::to_string(&*eng_view)
            .unwrap()
            .contains("first_monopoly_act")
    );

    // 本机调试查询只接受空 args 并拒绝观察者/他国目标参数。
    for bad_args in [
        Map::from_iter([("tag".to_owned(), json!("ENG"))]),
        Map::from_iter([("country".to_owned(), json!("ENG"))]),
        Map::from_iter([("policy_id".to_owned(), json!("first_tax_act"))]),
        Map::from_iter([("policy_id".to_owned(), json!(5))]),
    ] {
        assert_eq!(
            session.query("policies", &bad_args).unwrap_err().code,
            "query.invalid_argument"
        );
    }
    assert_eq!(
        session_read(&world, &simulation, None)
            .query("policies", &Map::new())
            .unwrap_err()
            .code,
        "session.no_player"
    );
    let eng_session = session_read(&world, &simulation, Some("ENG"));
    let eng_session_view = policy_view(&eng_session);
    assert_eq!(eng_session_view.country, "ENG");
    assert!(eng_session_view.policies.is_empty());

    // country 报告仅向本人附轻量摘要，不含候选、报价或私有明细。
    let own_country = session.query("country", &Map::new()).unwrap();
    let summary = &own_country["policies"];
    assert_eq!(summary["country"], "FRA");
    assert_eq!(summary["status"], "active");
    assert!(summary["block"].is_null());
    assert_eq!(summary["revision"], 1);
    assert_eq!(summary["active_count"], 1);
    assert_eq!(summary["total_used"], 1);
    assert_eq!(summary["total_limit"], 5);
    assert_eq!(summary["monthly_due"], 0);
    assert_eq!(summary["next_month_charge"], 0);
    assert_eq!(summary["planned_stop_count"], 0);
    let summary_text = summary.to_string();
    assert!(!summary_text.contains("first_monopoly_act"));
    assert!(!summary_text.contains("expected"));
    assert!(!summary_text.contains("modifiers"));
    let mut foreign_args = Map::new();
    foreign_args.insert("tag".into(), json!("ENG"));
    let foreign_country = session.query("country", &foreign_args).unwrap();
    assert!(foreign_country.get("policies").is_none());
    let observer_foreign = session_read(&world, &simulation, None)
        .query("country", &foreign_args)
        .unwrap();
    assert!(observer_foreign.get("policies").is_none());
    let observer_own_tag = session_read(&world, &simulation, None)
        .query(
            "country",
            &Map::from_iter([("tag".to_owned(), json!("FRA"))]),
        )
        .unwrap();
    assert!(observer_own_tag.get("policies").is_none());
    let eng_country = eng_session.query("country", &Map::new()).unwrap();
    assert_eq!(eng_country["policies"]["country"], "ENG");
    assert_eq!(eng_country["policies"]["active_count"], 0);
    assert_eq!(eng_country["policies"]["revision"], 0);
    assert!(eng_country["policies"].get("total_used").is_some());
    assert!(eng_country["policies"].get("first_monopoly_act").is_none());
}

#[test]
fn policies_query_reports_missing_or_bad_configuration_without_fabricating_zeros() {
    let base = opening();
    let base_start = base.start_date();
    let base_world = base.into_world();
    let base_simulation = Simulation::new(base_start);
    let base_session = session_read(&base_world, &base_simulation, Some("FRA"));
    let missing = policy_view(&base_session);
    assert_eq!(missing.country, "FRA");
    assert_eq!(missing.status, PolicyStatus::Blocked);
    assert_eq!(missing.block, Some(PolicyBlock::MissingParameter));
    assert!(missing.capacity.is_none());
    assert!(missing.monthly.is_none());
    assert!(missing.policies.is_empty());
    assert_eq!(missing.catalog.definitions, 0);
    assert!(!missing.catalog.parameter_gaps.is_empty());
    let missing_json = serde_json::to_value(&missing).unwrap();
    assert!(missing_json["capacity"].is_null());
    assert!(missing_json["monthly"].is_null());
    let missing_summary = &base_session.query("country", &Map::new()).unwrap()["policies"];
    assert_eq!(missing_summary["status"], "blocked");
    assert_eq!(missing_summary["block"], "missing_parameter");
    assert!(missing_summary["total_used"].is_null());
    assert!(missing_summary["total_limit"].is_null());
    assert!(missing_summary["monthly_due"].is_null());
    assert!(missing_summary["next_month_charge"].is_null());
    assert!(missing_summary["planned_stop_count"].is_null());
    assert_eq!(missing_summary["active_count"], 0);
    assert_eq!(missing_summary["revision"], 0);
    let missing_summary_text = missing_summary.to_string();
    assert!(!missing_summary_text.contains("total_limit\":0"));
    assert!(!missing_summary_text.contains("monthly_due\":0"));

    let bad_opening = policy_opening_with_defines(POLICY_BAD_DEFINES);
    let bad_start = bad_opening.start_date();
    let bad_world = bad_opening.into_world();
    let bad_simulation = Simulation::new(bad_start);
    let bad_session = session_read(&bad_world, &bad_simulation, Some("FRA"));
    let bad = policy_view(&bad_session);
    assert_eq!(bad.status, PolicyStatus::Blocked);
    assert_eq!(bad.block, Some(PolicyBlock::InvalidParameter));
    assert!(bad.capacity.is_none());
    assert!(bad.monthly.is_none());
    assert!(!bad.catalog.parameter_gaps.is_empty());
    assert!(
        bad.catalog
            .parameter_gaps
            .iter()
            .any(|gap| gap.code == PolicySupportGapCode::InvalidParameter)
    );
    assert!(
        bad.policies.is_empty(),
        "blocked parameters must not offer candidates"
    );
    let bad_filtered = build_policies(
        &bad_world,
        "FRA",
        bad_start,
        Some(&["FRA"]),
        false,
        Some("first_tax_act"),
    );
    assert_eq!(bad_filtered.policies.len(), 1);
    let blocked_row = &bad_filtered.policies[0];
    assert!(!blocked_row.executable);
    assert!(!blocked_row.supported);
    assert!(
        blocked_row
            .gaps
            .iter()
            .any(|gap| gap.code == PolicySupportGapCode::InvalidParameter)
    );
    assert_eq!(blocked_row.enable.block, Some(PolicyBlock::Unsupported));
    assert!(!blocked_row.enable.available);
    assert!(!blocked_row.enable.can_submit);
    assert!(blocked_row.enable.expected.is_none());
    assert!(blocked_row.enable.quote.expected.is_none());
    let bad_summary = &bad_session.query("country", &Map::new()).unwrap()["policies"];
    assert_eq!(bad_summary["status"], "blocked");
    assert_eq!(bad_summary["block"], "invalid_parameter");
    assert!(bad_summary["total_used"].is_null());
    assert!(bad_summary["monthly_due"].is_null());
    let menu = bad_session.legal("policies", &Map::new()).unwrap();
    assert!(menu["actions"].as_array().unwrap().is_empty());
    let filtered_menu = bad_session
        .legal(
            "policies",
            &Map::from_iter([("policy_id".to_owned(), json!("first_tax_act"))]),
        )
        .unwrap();
    let filtered_actions = filtered_menu["actions"].as_array().unwrap();
    assert_eq!(filtered_actions.len(), 2);
    for action in filtered_actions {
        assert_eq!(action["kind"], "set_policy");
        assert_eq!(action["available"], false);
        assert_eq!(action["error_code"], "policy.unsupported");
        assert!(action["args"].get("expected").is_none());
        assert!(action["quote"]["expected"].is_null());
    }

    // 免费格来源二选一：缺 BASE_FREE_POLICIES 时采用 FREE_POLICIES_PER_CATEGORY 并注明来源。
    let alt_opening = policy_opening_with_defines(POLICY_ALTERNATIVE_FREE_DEFINES);
    let alt_start = alt_opening.start_date();
    let alt_world = alt_opening.into_world();
    let alt_simulation = Simulation::new(alt_start);
    let alt_session = session_read(&alt_world, &alt_simulation, Some("FRA"));
    let alt = policy_view(&alt_session);
    assert_eq!(alt.status, PolicyStatus::Active);
    let alt_capacity = alt.capacity.as_ref().unwrap();
    assert_eq!(
        alt_capacity.free_base_source,
        PolicyFreeBaseSource::AlternativeFree
    );
    assert_eq!(alt_capacity.base_free, 1);
    assert_eq!(alt_capacity.alternative_free, Some(1));
    assert_eq!(alt_capacity.kind(MonarchPowerKind::Adm).free, 1);

    // 日期算术溢出保留为逐动作阻断且不生成可提交预期快照。
    let overflow_opening = policy_opening_with_defines(POLICY_OVERFLOW_DEFINES);
    let overflow_start = overflow_opening.start_date();
    let overflow_world = overflow_opening.into_world();
    let overflow_simulation = Simulation::new(overflow_start);
    let overflow_view = build_policies(
        &overflow_world,
        "FRA",
        overflow_start,
        Some(&["FRA"]),
        false,
        Some("first_tax_act"),
    );
    assert_eq!(
        overflow_view.capacity.as_ref().unwrap().minimum_years,
        400_000_000
    );
    assert_eq!(overflow_view.policies.len(), 1);
    let overflow_row = &overflow_view.policies[0];
    assert_eq!(overflow_row.enable.block, Some(PolicyBlock::Overflow));
    assert_eq!(
        overflow_row.enable.error_code.as_deref(),
        Some("policy.overflow")
    );
    assert!(!overflow_row.enable.available);
    assert!(overflow_row.enable.expected.is_none());
    assert!(overflow_row.enable.quote.expected.is_none());
    assert_eq!(overflow_row.disable.block, Some(PolicyBlock::Overflow));
    let overflow_session = session_read(&overflow_world, &overflow_simulation, Some("FRA"));
    let default_overflow = policy_view(&overflow_session);
    assert_eq!(default_overflow.status, PolicyStatus::Active);
    assert!(default_overflow.capacity.is_some());
    assert!(default_overflow.policies.is_empty());
    let overflow_menu = overflow_session
        .legal(
            "policies",
            &Map::from_iter([("policy_id".to_owned(), json!("first_tax_act"))]),
        )
        .unwrap();
    let overflow_actions = overflow_menu["actions"].as_array().unwrap();
    assert_eq!(overflow_actions.len(), 2);
    for action in overflow_actions {
        assert_eq!(action["available"], false);
        assert_eq!(action["error_code"], "policy.overflow");
        assert_eq!(action["quote"]["block"], "overflow");
        assert!(action["args"].get("expected").is_none());
        assert!(action["quote"]["expected"].is_null());
    }
}

#[test]
fn policy_legal_actions_share_quotes_and_execute_through_protocol() {
    let (mut world, mut simulation, start) = policy_world();
    grant_country_power(
        &mut world,
        &mut simulation,
        "FRA",
        MonarchPowerKind::Adm,
        999,
    );
    grant_country_power(
        &mut world,
        &mut simulation,
        "FRA",
        MonarchPowerKind::Dip,
        999,
    );
    grant_country_power(
        &mut world,
        &mut simulation,
        "FRA",
        MonarchPowerKind::Mil,
        999,
    );
    select_idea_group(&mut world, &simulation, "FRA", "trade_ideas");
    select_idea_group(&mut world, &simulation, "FRA", "economic_ideas");

    // 两组已选但未购满：可见候选全部因理念不完整禁用，不伪造可用报价。
    let incomplete_view = policy_view(&session_read(&world, &simulation, Some("FRA")));
    let incomplete = policy_entry(&incomplete_view, "first_tax_act");
    assert!(!incomplete.active);
    assert_eq!(incomplete.enable.block, Some(PolicyBlock::IdeasIncomplete));
    assert!(!incomplete.enable.available);
    let incomplete_menu = session_read(&world, &simulation, Some("FRA"))
        .legal("policies", &Map::new())
        .unwrap();
    assert_eq!(incomplete_menu["scope"], "policies");
    let incomplete_actions = incomplete_menu["actions"].as_array().unwrap();
    assert_eq!(incomplete_actions.len(), 14);
    let blocked = legal_policy_action(&incomplete_menu, "first_tax_act", true);
    assert_eq!(blocked["kind"], "set_policy");
    assert_eq!(blocked["available"], false);
    assert_eq!(blocked["error_code"], "policy.ideas_incomplete");
    assert_eq!(blocked["quote"]["block"], "ideas_incomplete");
    assert!(blocked["args"]["expected"].is_object());
    assert_eq!(
        protocol_command(
            &mut world,
            &simulation,
            Some("FRA"),
            "set_policy",
            blocked["args"].as_object().unwrap(),
        )
        .0,
        "policy.ideas_incomplete"
    );
    assert_eq!(world.country("FRA").unwrap().policies().revision(), 0);

    // 观察者、他国与非法参数不返回可执行报价或预期快照。
    for bad_args in [
        Map::from_iter([("tag".to_owned(), json!("ENG"))]),
        Map::from_iter([("country".to_owned(), json!("ENG"))]),
        Map::from_iter([("active".to_owned(), json!(true))]),
        Map::from_iter([("policy_id".to_owned(), json!(5))]),
        Map::from_iter([("policy_id".to_owned(), Value::Null)]),
        Map::from_iter([("policy_id".to_owned(), json!(true))]),
        Map::from_iter([("policy_id".to_owned(), json!(["first_tax_act"]))]),
        Map::from_iter([("policy_id".to_owned(), json!(""))]),
        Map::from_iter([("policy_id".to_owned(), json!(" first_tax_act"))]),
        Map::from_iter([("policy_ids".to_owned(), json!(["first_tax_act"]))]),
    ] {
        assert_eq!(
            session_read(&world, &simulation, Some("FRA"))
                .legal("policies", &bad_args)
                .unwrap_err()
                .code,
            "legal.invalid_argument"
        );
    }
    let unknown_menu = session_read(&world, &simulation, Some("FRA"))
        .legal(
            "policies",
            &Map::from_iter([("policy_id".to_owned(), json!("ghost_policy"))]),
        )
        .unwrap();
    let unknown_actions = unknown_menu["actions"].as_array().unwrap();
    assert_eq!(unknown_actions.len(), 2);
    for action in unknown_actions {
        assert_eq!(action["kind"], "set_policy");
        assert_eq!(action["args"]["policy_id"], "ghost_policy");
        assert_eq!(action["available"], false);
        assert_eq!(action["error_code"], "policy.unknown");
        assert_eq!(action["quote"]["block"], "unknown");
        assert!(action["args"].get("expected").is_none());
    }
    let invisible_menu = session_read(&world, &simulation, Some("FRA"))
        .legal(
            "policies",
            &Map::from_iter([("policy_id".to_owned(), json!("quality_gate_act"))]),
        )
        .unwrap();
    let invisible = legal_policy_action(&invisible_menu, "quality_gate_act", true);
    assert_eq!(invisible["available"], false);
    assert_eq!(invisible["error_code"], "policy.not_visible");
    assert_eq!(invisible["quote"]["block"], "not_visible");
    assert_eq!(
        session_read(&world, &simulation, None)
            .legal("policies", &Map::new())
            .unwrap_err()
            .code,
        "session.no_player"
    );
    let eng_menu = session_read(&world, &simulation, Some("ENG"))
        .legal("policies", &Map::new())
        .unwrap();
    assert!(eng_menu["actions"].as_array().unwrap().is_empty());
    assert!(!eng_menu.to_string().contains("first_tax_act"));

    // 购满两组理念后候选解锁；legal 与 quote_policy 同源。
    buy_idea(&mut world, &simulation, "FRA", "trade_ideas", "trade_idea");
    buy_idea(
        &mut world,
        &simulation,
        "FRA",
        "economic_ideas",
        "economic_idea",
    );
    world.take_change_log();
    let adm_before = world.country("FRA").unwrap().monarch_power.adm;
    assert_eq!(adm_before, 599);
    let tax_before = world.province_monthly_tax(1).unwrap();
    let budget_tax_before = world.country_monthly_budget("FRA").unwrap().tax;
    let production_before = world.province_monthly_production(1).unwrap();
    let session = session_read(&world, &simulation, Some("FRA"));
    let menu = session.legal("policies", &Map::new()).unwrap();
    let actions = menu["actions"].as_array().unwrap();
    assert_eq!(actions.len(), 14);
    for action in actions {
        assert_eq!(action["kind"], "set_policy");
        let policy_id = action["args"]["policy_id"].as_str().unwrap();
        let active = action["args"]["active"].as_bool().unwrap();
        let quote = world.quote_policy("FRA", policy_id, active, start, Some(&["FRA"]));
        assert_eq!(action["quote"], json!(quote));
        assert_eq!(action["available"], quote.available);
        assert_eq!(action["can_submit"], quote.available);
        if let Some(expected) = &quote.expected {
            assert_eq!(action["args"]["expected"], json!(expected));
        } else {
            assert!(action["args"].get("expected").is_none());
        }
        match quote.block {
            Some(block) => assert_eq!(action["error_code"], block.error_code()),
            None => assert!(action["error_code"].is_null()),
        }
    }

    // 启用首个 ADM 政策：免费格不扣余额、真实税收收益生效、修订与事件一致。
    let first_tax = legal_policy_action(&menu, "first_tax_act", true);
    assert_eq!(first_tax["available"], true);
    assert!(first_tax["error_code"].is_null());
    let first_tax_expected: augustus_core::PolicyExpectation =
        serde_json::from_value(first_tax["args"]["expected"].clone()).unwrap();
    assert_eq!(first_tax_expected.charge_now, 0);
    assert_eq!(first_tax_expected.monthly_after, 0);
    assert_eq!(first_tax_expected.balance_before, 599);
    assert_eq!(first_tax_expected.limit, 3);
    assert_eq!(first_tax_expected.free, 1);
    assert_eq!(first_tax_expected.used, 0);
    assert_eq!(first_tax_expected.total_limit, 5);
    assert_eq!(first_tax_expected.total_used, 0);
    assert_eq!(first_tax_expected.power, MonarchPowerKind::Adm);
    assert_eq!(first_tax_expected.previous_started_on, None);
    assert_eq!(
        first_tax_expected.earliest_revoke_on,
        start.checked_add_months(12)
    );
    let first_tax_args = first_tax["args"].as_object().unwrap().clone();
    let reply = SessionEvents::default()
        .execute(
            &mut world,
            &simulation,
            Some("FRA"),
            "set_policy",
            &first_tax_args,
        )
        .unwrap();
    assert_eq!(reply.events.len(), 1);
    assert_eq!(
        reply.events[0].kind,
        EventKind::PolicyChanged {
            country: "FRA".into(),
            policy_id: "first_tax_act".into(),
            active: true,
            reason: PolicyChangeReason::Manual,
        }
    );
    assert_eq!(world.country("FRA").unwrap().policies().revision(), 1);
    assert_eq!(world.country("FRA").unwrap().monarch_power.adm, 599);
    let domains = world.change_log().domains;
    for required in [
        DirtyDomains::POLICIES,
        DirtyDomains::SCRIPT,
        DirtyDomains::MODIFIERS,
        DirtyDomains::MONARCH_PWR,
        DirtyDomains::TREASURY,
        DirtyDomains::PROVINCE_ECO,
    ] {
        assert!(domains.contains(required), "missing domain {required:?}");
    }
    let tax_after = world.province_monthly_tax(1).unwrap();
    assert!(tax_after > tax_before, "{tax_before} -> {tax_after}");
    let budget_tax_after = world.country_monthly_budget("FRA").unwrap().tax;
    assert!(
        budget_tax_after > budget_tax_before,
        "{budget_tax_before} -> {budget_tax_after}"
    );
    let tax_breakdown = world
        .country_modifier_breakdown("FRA", ModifierKey::GlobalTaxModifier)
        .unwrap();
    assert!(tax_breakdown.entries.iter().any(|entry| {
        entry.source
            == ModifierSource::Policy {
                policy_id: "first_tax_act".into(),
            }
    }));

    // 已开启再启用给 already_active；原包重放给 stale_quote；锁期内取消给 locked。
    let after_first = session_read(&world, &simulation, Some("FRA"))
        .legal("policies", &Map::new())
        .unwrap();
    let already = legal_policy_action(&after_first, "first_tax_act", true);
    assert_eq!(already["available"], false);
    assert_eq!(already["error_code"], "policy.already_active");
    assert!(already["args"]["expected"].is_object());
    let locked = legal_policy_action(&after_first, "first_tax_act", false);
    assert_eq!(locked["available"], false);
    assert_eq!(locked["error_code"], "policy.locked");
    let locked_expected: augustus_core::PolicyExpectation =
        serde_json::from_value(locked["args"]["expected"].clone()).unwrap();
    assert_eq!(locked_expected.previous_started_on, Some(start));
    assert_eq!(
        locked_expected.earliest_revoke_on,
        start.checked_add_months(12)
    );
    world.take_change_log();
    let protocol_revision = world.change_log().revision;
    assert_eq!(
        protocol_command(
            &mut world,
            &simulation,
            Some("FRA"),
            "set_policy",
            already["args"].as_object().unwrap(),
        )
        .0,
        "policy.already_active"
    );
    assert_eq!(
        protocol_command(
            &mut world,
            &simulation,
            Some("FRA"),
            "set_policy",
            &first_tax_args,
        )
        .0,
        "policy.stale_quote"
    );
    assert_eq!(
        protocol_command(
            &mut world,
            &simulation,
            Some("FRA"),
            "set_policy",
            locked["args"].as_object().unwrap(),
        )
        .0,
        "policy.locked"
    );
    assert_eq!(world.country("FRA").unwrap().policies().revision(), 1);
    assert_eq!(world.country("FRA").unwrap().monarch_power.adm, 599);
    assert_eq!(world.change_log().revision, protocol_revision);

    // 启用第二项 ADM 政策：占用付费格，当期为差额 1，真实生产效率收益生效。
    let second = legal_policy_action(&after_first, "first_monopoly_act", true);
    assert_eq!(second["available"], true);
    let second_expected: augustus_core::PolicyExpectation =
        serde_json::from_value(second["args"]["expected"].clone()).unwrap();
    assert_eq!(second_expected.charge_now, 1);
    assert_eq!(second_expected.monthly_after, 1);
    assert_eq!(second_expected.balance_before, 599);
    assert_eq!(second_expected.used, 1);
    let reply = SessionEvents::default()
        .execute(
            &mut world,
            &simulation,
            Some("FRA"),
            "set_policy",
            second["args"].as_object().unwrap(),
        )
        .unwrap();
    assert_eq!(reply.events.len(), 1);
    assert_eq!(
        reply.events[0].kind,
        EventKind::PolicyChanged {
            country: "FRA".into(),
            policy_id: "first_monopoly_act".into(),
            active: true,
            reason: PolicyChangeReason::Manual,
        }
    );
    assert_eq!(world.country("FRA").unwrap().policies().revision(), 2);
    assert_eq!(world.country("FRA").unwrap().monarch_power.adm, 598);
    let domains = world.change_log().domains;
    assert!(domains.contains(DirtyDomains::TRADE));
    let production_after = world.province_monthly_production(1).unwrap();
    assert!(
        production_after > production_before,
        "{production_before} -> {production_after}"
    );
    let production_breakdown = world
        .country_modifier_breakdown("FRA", ModifierKey::ProductionEfficiency)
        .unwrap();
    assert!(production_breakdown.entries.iter().any(|entry| {
        entry.source
            == ModifierSource::Policy {
                policy_id: "first_monopoly_act".into(),
            }
    }));

    // 第三项 ADM 占满分系容量；第四项 ADM 无槽，跨系到总限后 MIL 被总限阻断。
    let menu_two = session_read(&world, &simulation, Some("FRA"))
        .legal("policies", &Map::new())
        .unwrap();
    let third = legal_policy_action(&menu_two, "adm_extra_a", true);
    assert_eq!(third["available"], true);
    let third_expected: augustus_core::PolicyExpectation =
        serde_json::from_value(third["args"]["expected"].clone()).unwrap();
    assert_eq!(third_expected.charge_now, 1);
    assert_eq!(third_expected.monthly_after, 2);
    assert_eq!(third_expected.used, 2);
    SessionEvents::default()
        .execute(
            &mut world,
            &simulation,
            Some("FRA"),
            "set_policy",
            third["args"].as_object().unwrap(),
        )
        .unwrap();
    assert_eq!(world.country("FRA").unwrap().monarch_power.adm, 597);
    assert_eq!(world.country("FRA").unwrap().policies().revision(), 3);

    let menu_three = session_read(&world, &simulation, Some("FRA"))
        .legal("policies", &Map::new())
        .unwrap();
    let no_slot = legal_policy_action(&menu_three, "adm_extra_b", true);
    assert_eq!(no_slot["available"], false);
    assert_eq!(no_slot["error_code"], "policy.no_slot");
    assert_eq!(no_slot["quote"]["block"], "no_slot");
    assert!(no_slot["args"]["expected"].is_object());
    world.take_change_log();
    let no_slot_revision = world.change_log().revision;
    assert_eq!(
        protocol_command(
            &mut world,
            &simulation,
            Some("FRA"),
            "set_policy",
            no_slot["args"].as_object().unwrap(),
        )
        .0,
        "policy.no_slot"
    );
    assert_eq!(world.country("FRA").unwrap().policies().revision(), 3);
    assert_eq!(world.change_log().revision, no_slot_revision);

    let dip_menu = menu_three.clone();
    let dip_first = legal_policy_action(&dip_menu, "first_dip_act", true);
    assert_eq!(dip_first["available"], true);
    let dip_first_expected: augustus_core::PolicyExpectation =
        serde_json::from_value(dip_first["args"]["expected"].clone()).unwrap();
    assert_eq!(dip_first_expected.charge_now, 0);
    assert_eq!(dip_first_expected.monthly_after, 0);
    SessionEvents::default()
        .execute(
            &mut world,
            &simulation,
            Some("FRA"),
            "set_policy",
            dip_first["args"].as_object().unwrap(),
        )
        .unwrap();
    let dipped_menu = session_read(&world, &simulation, Some("FRA"))
        .legal("policies", &Map::new())
        .unwrap();
    let dip_second = legal_policy_action(&dipped_menu, "second_dip_act", true);
    assert_eq!(dip_second["available"], true);
    let dip_second_expected: augustus_core::PolicyExpectation =
        serde_json::from_value(dip_second["args"]["expected"].clone()).unwrap();
    assert_eq!(dip_second_expected.charge_now, 1);
    assert_eq!(dip_second_expected.monthly_after, 1);
    assert_eq!(dip_second_expected.total_used, 4);
    SessionEvents::default()
        .execute(
            &mut world,
            &simulation,
            Some("FRA"),
            "set_policy",
            dip_second["args"].as_object().unwrap(),
        )
        .unwrap();
    assert_eq!(world.country("FRA").unwrap().monarch_power.dip, 598);
    assert_eq!(world.country("FRA").unwrap().policies().revision(), 5);

    let full_menu = session_read(&world, &simulation, Some("FRA"))
        .legal("policies", &Map::new())
        .unwrap();
    let total_limit = legal_policy_action(&full_menu, "first_mil_act", true);
    assert_eq!(total_limit["available"], false);
    assert_eq!(total_limit["error_code"], "policy.total_limit");
    assert_eq!(total_limit["quote"]["block"], "total_limit");
    assert!(total_limit["args"]["expected"].is_object());
    world.take_change_log();
    let total_limit_revision = world.change_log().revision;
    assert_eq!(
        protocol_command(
            &mut world,
            &simulation,
            Some("FRA"),
            "set_policy",
            total_limit["args"].as_object().unwrap(),
        )
        .0,
        "policy.total_limit"
    );
    assert_eq!(world.country("FRA").unwrap().policies().revision(), 5);
    assert_eq!(world.change_log().revision, total_limit_revision);

    let full_view = policy_view(&session_read(&world, &simulation, Some("FRA")));
    assert_eq!(full_view.revision, 5);
    assert_eq!(full_view.status, PolicyStatus::Active);
    let capacity = full_view.capacity.as_ref().unwrap();
    assert_eq!(capacity.total_used, 5);
    assert_eq!(capacity.total_limit, 5);
    assert_eq!(capacity.kind(MonarchPowerKind::Adm).used, 3);
    assert_eq!(capacity.kind(MonarchPowerKind::Dip).used, 2);
    let monthly = full_view.monthly.as_ref().unwrap();
    assert_eq!(monthly.raw_monthly_total, 3);
    assert_eq!(monthly.charge_total, 3);
    assert!(monthly.planned_stops.is_empty());
    let adm_plan = monthly.kind(MonarchPowerKind::Adm);
    assert_eq!(adm_plan.charge, 2);
    assert_eq!(adm_plan.balance_before, 597);
    assert_eq!(adm_plan.balance_after, 595);
    assert_eq!(adm_plan.items.len(), 3);
    assert_eq!(adm_plan.items.iter().filter(|item| item.free).count(), 1);
    assert_eq!(
        adm_plan
            .items
            .iter()
            .filter(|item| item.kept && !item.free)
            .count(),
        2
    );
    let dip_plan = monthly.kind(MonarchPowerKind::Dip);
    assert_eq!(dip_plan.charge, 1);
    assert_eq!(dip_plan.balance_before, 598);
    assert_eq!(dip_plan.balance_after, 597);
    let mil_plan = monthly.kind(MonarchPowerKind::Mil);
    assert_eq!(mil_plan.charge, 0);
    assert_eq!(mil_plan.balance_before, 999);
    assert_eq!(mil_plan.balance_after, 999);
    assert_eq!(
        full_view
            .policies
            .iter()
            .find(|policy| policy.id == "adm_extra_b")
            .unwrap()
            .enable
            .block,
        Some(PolicyBlock::NoSlot)
    );
    assert_eq!(
        full_view
            .policies
            .iter()
            .find(|policy| policy.id == "first_mil_act")
            .unwrap()
            .enable
            .block,
        Some(PolicyBlock::TotalLimit)
    );
    let active_ids: Vec<_> = world
        .country("FRA")
        .unwrap()
        .policies()
        .active()
        .keys()
        .cloned()
        .collect();
    assert_eq!(
        active_ids,
        [
            "adm_extra_a",
            "first_dip_act",
            "first_monopoly_act",
            "first_tax_act",
            "second_dip_act",
        ]
    );

    // 余额不足：空账本仅能开启免费项，第二项付费项在报价和提交都返回 insufficient。
    let (mut poor_world, mut poor_simulation, poor_start) = policy_world();
    grant_country_power(
        &mut poor_world,
        &mut poor_simulation,
        "FRA",
        MonarchPowerKind::Adm,
        999,
    );
    grant_country_power(
        &mut poor_world,
        &mut poor_simulation,
        "FRA",
        MonarchPowerKind::Dip,
        999,
    );
    select_idea_group(&mut poor_world, &poor_simulation, "FRA", "trade_ideas");
    select_idea_group(&mut poor_world, &poor_simulation, "FRA", "economic_ideas");
    buy_idea(
        &mut poor_world,
        &poor_simulation,
        "FRA",
        "trade_ideas",
        "trade_idea",
    );
    buy_idea(
        &mut poor_world,
        &poor_simulation,
        "FRA",
        "economic_ideas",
        "economic_idea",
    );
    set_country_power(
        &mut poor_world,
        &mut poor_simulation,
        "FRA",
        MonarchPowerKind::Adm,
        0,
    );
    let poor_menu = session_read(&poor_world, &poor_simulation, Some("FRA"))
        .legal("policies", &Map::new())
        .unwrap();
    let free = legal_policy_action(&poor_menu, "first_tax_act", true);
    assert_eq!(free["available"], true);
    assert_eq!(free["args"]["expected"]["balance_before"], 0);
    assert_eq!(free["args"]["expected"]["charge_now"], 0);
    SessionEvents::default()
        .execute(
            &mut poor_world,
            &poor_simulation,
            Some("FRA"),
            "set_policy",
            free["args"].as_object().unwrap(),
        )
        .unwrap();
    let poor_after_free = session_read(&poor_world, &poor_simulation, Some("FRA"))
        .legal("policies", &Map::new())
        .unwrap();
    let paid = legal_policy_action(&poor_after_free, "first_monopoly_act", true);
    assert_eq!(paid["available"], false);
    assert_eq!(paid["error_code"], "policy.insufficient");
    assert_eq!(paid["quote"]["block"], "insufficient");
    let paid_expected: augustus_core::PolicyExpectation =
        serde_json::from_value(paid["args"]["expected"].clone()).unwrap();
    assert_eq!(paid_expected.balance_before, 0);
    assert_eq!(paid_expected.charge_now, 1);
    let before_state = poor_world.country("FRA").unwrap().policies().clone();
    let before_revision = poor_world.change_log().revision;
    assert_eq!(
        protocol_command(
            &mut poor_world,
            &poor_simulation,
            Some("FRA"),
            "set_policy",
            paid["args"].as_object().unwrap(),
        )
        .0,
        "policy.insufficient"
    );
    assert_eq!(poor_world.country("FRA").unwrap().policies(), &before_state);
    assert_eq!(poor_world.change_log().revision, before_revision);
    assert_eq!(poor_world.country("FRA").unwrap().monarch_power.adm, 0);
    let not_active = legal_policy_action(&poor_after_free, "first_monopoly_act", false);
    assert_eq!(not_active["available"], false);
    assert_eq!(not_active["error_code"], "policy.not_active");
    assert_eq!(
        protocol_command(
            &mut poor_world,
            &poor_simulation,
            Some("FRA"),
            "set_policy",
            not_active["args"].as_object().unwrap(),
        )
        .0,
        "policy.not_active"
    );
    assert_eq!(poor_world.country("FRA").unwrap().policies().revision(), 1);
    assert_eq!(
        poor_world
            .country("FRA")
            .unwrap()
            .policies()
            .started_on("first_tax_act"),
        Some(poor_start)
    );
}

#[test]
fn policy_monthly_renewal_cancellation_and_shortfall_follow_declared_dates() {
    let (mut world, mut simulation, start) = policy_world();
    complete_policy_groups(&mut world, &mut simulation, "FRA");
    set_country_power(&mut world, &mut simulation, "FRA", MonarchPowerKind::Adm, 2);
    for (policy_id, expected_balance, expected_charge) in
        [("first_tax_act", 2, 0), ("first_monopoly_act", 2, 1)]
    {
        let menu = session_read(&world, &simulation, Some("FRA"))
            .legal("policies", &Map::new())
            .unwrap();
        let action = legal_policy_action(&menu, policy_id, true);
        assert_eq!(action["available"], true);
        let expected: augustus_core::PolicyExpectation =
            serde_json::from_value(action["args"]["expected"].clone()).unwrap();
        assert_eq!(expected.balance_before, expected_balance);
        assert_eq!(expected.charge_now, expected_charge);
        SessionEvents::default()
            .execute(
                &mut world,
                &simulation,
                Some("FRA"),
                "set_policy",
                action["args"].as_object().unwrap(),
            )
            .unwrap();
    }
    assert_eq!(world.country("FRA").unwrap().monarch_power.adm, 1);
    assert_eq!(world.country("FRA").unwrap().policies().revision(), 2);
    let earliest = start.checked_add_months(12).unwrap();
    assert_eq!(earliest.to_string(), "1445.11.11");
    let before_month = policy_view(&session_read(&world, &simulation, Some("FRA")));
    assert_eq!(before_month.revision, 2);
    assert_eq!(before_month.monthly.as_ref().unwrap().charge_total, 1);
    let adm_plan = before_month
        .monthly
        .as_ref()
        .unwrap()
        .kind(MonarchPowerKind::Adm);
    assert_eq!(adm_plan.balance_before, 1);
    assert_eq!(adm_plan.charge, 1);
    assert_eq!(adm_plan.balance_after, 0);
    assert!(adm_plan.stops.is_empty());
    assert_eq!(adm_plan.items.iter().filter(|item| item.kept).count(), 2);
    for policy in &before_month.policies {
        if policy.active {
            assert_eq!(policy.started_on, Some(start));
            assert_eq!(policy.earliest_revoke_on, Some(earliest));
            assert_eq!(policy.disable.block, Some(PolicyBlock::Locked));
        }
    }

    // 跨月续费：余额恰好足额，保留两项且修订号不变，不发事件。
    let next_month = next_month_start(start);
    let mut sink = EventSink::for_commit();
    let first_advance = days_until(start, next_month);
    let advanced = simulation.advance_days_with_events(
        &mut world,
        first_advance,
        Some("FRA"),
        Some(&mut sink),
    );
    assert_eq!(advanced.days, first_advance);
    assert_eq!(simulation.clock().date(), next_month);
    assert!(
        !sink
            .drain()
            .any(|event| matches!(event.kind, EventKind::PolicyChanged { .. }))
    );
    assert_eq!(world.country("FRA").unwrap().policies().revision(), 2);
    let active_after_month: Vec<_> = world
        .country("FRA")
        .unwrap()
        .policies()
        .active()
        .keys()
        .cloned()
        .collect();
    assert_eq!(active_after_month, ["first_monopoly_act", "first_tax_act"]);
    let after_month = policy_view(&session_read(&world, &simulation, Some("FRA")));
    assert_eq!(after_month.revision, 2);
    let after_month_plan = after_month
        .monthly
        .as_ref()
        .unwrap()
        .kind(MonarchPowerKind::Adm);
    assert_eq!(after_month_plan.charge, 1);
    assert_eq!(
        after_month_plan.balance_before,
        world.country("FRA").unwrap().monarch_power.adm
    );
    assert_eq!(
        after_month_plan.balance_after,
        after_month_plan.balance_before - 1
    );
    assert!(after_month_plan.stops.is_empty());

    // 最早可撤日前一日仍锁期；到期日当天可撤。
    let day_before_earliest = GameDate::new(1445, 11, 10).unwrap();
    let current = simulation.clock().date();
    assert!(current < day_before_earliest);
    let to_day_before = days_until(current, day_before_earliest);
    simulation.advance_days_with_events(&mut world, to_day_before, Some("FRA"), Some(&mut sink));
    assert_eq!(simulation.clock().date(), day_before_earliest);
    sink.drain().for_each(drop);
    assert_eq!(world.country("FRA").unwrap().policies().revision(), 2);
    let before_boundary_menu = session_read(&world, &simulation, Some("FRA"))
        .legal("policies", &Map::new())
        .unwrap();
    let still_locked = legal_policy_action(&before_boundary_menu, "first_monopoly_act", false);
    assert_eq!(still_locked["available"], false);
    assert_eq!(still_locked["error_code"], "policy.locked");
    assert_eq!(
        protocol_command(
            &mut world,
            &simulation,
            Some("FRA"),
            "set_policy",
            still_locked["args"].as_object().unwrap(),
        )
        .0,
        "policy.locked"
    );
    assert_eq!(world.country("FRA").unwrap().policies().revision(), 2);

    simulation.advance_days_with_events(&mut world, 1, Some("FRA"), Some(&mut sink));
    assert_eq!(simulation.clock().date(), earliest);
    sink.drain().for_each(drop);
    let on_boundary_menu = session_read(&world, &simulation, Some("FRA"))
        .legal("policies", &Map::new())
        .unwrap();
    let cancel = legal_policy_action(&on_boundary_menu, "first_monopoly_act", false);
    assert_eq!(cancel["available"], true);
    assert!(cancel["error_code"].is_null());
    let cancel_expected: augustus_core::PolicyExpectation =
        serde_json::from_value(cancel["args"]["expected"].clone()).unwrap();
    assert_eq!(cancel_expected.previous_started_on, Some(start));
    assert_eq!(cancel_expected.earliest_revoke_on, Some(earliest));
    let adm_before_cancel = world.country("FRA").unwrap().monarch_power.adm;
    let cancel_args = cancel["args"].as_object().unwrap().clone();
    let reply = SessionEvents::default()
        .execute(
            &mut world,
            &simulation,
            Some("FRA"),
            "set_policy",
            &cancel_args,
        )
        .unwrap();
    assert_eq!(reply.events.len(), 1);
    assert_eq!(
        reply.events[0].kind,
        EventKind::PolicyChanged {
            country: "FRA".into(),
            policy_id: "first_monopoly_act".into(),
            active: false,
            reason: PolicyChangeReason::Manual,
        }
    );
    assert_eq!(world.country("FRA").unwrap().policies().revision(), 3);
    assert_eq!(
        world.country("FRA").unwrap().monarch_power.adm,
        adm_before_cancel,
        "cancelling a policy must not refund past payments"
    );
    assert_eq!(
        world
            .country("FRA")
            .unwrap()
            .policies()
            .active()
            .keys()
            .cloned()
            .collect::<Vec<_>>(),
        ["first_tax_act"]
    );
    assert_eq!(
        protocol_command(
            &mut world,
            &simulation,
            Some("FRA"),
            "set_policy",
            &cancel_args,
        )
        .0,
        "policy.stale_quote"
    );

    // 重开重新计时：新的最早可撤日为当前日加声明年数，免费格仍归旧项。
    let after_cancel = policy_view(&session_read(&world, &simulation, Some("FRA")));
    assert_eq!(after_cancel.revision, 3);
    let after_cancel_capacity = after_cancel.capacity.as_ref().unwrap();
    let adm_capacity = after_cancel_capacity.kind(MonarchPowerKind::Adm);
    assert_eq!(
        (
            adm_capacity.used,
            adm_capacity.free_used,
            adm_capacity.paid_used
        ),
        (1, 1, 0)
    );
    assert_eq!(adm_capacity.monthly_due, 0);
    assert_eq!(after_cancel.monthly.as_ref().unwrap().charge_total, 0);
    // 余额不足预览并跨月自动停用：只保留免费项，发 insufficient 稳定事件。
    set_country_power(&mut world, &mut simulation, "FRA", MonarchPowerKind::Adm, 1);
    let reopen_menu = session_read(&world, &simulation, Some("FRA"))
        .legal("policies", &Map::new())
        .unwrap();
    let reopen = legal_policy_action(&reopen_menu, "first_monopoly_act", true);
    assert_eq!(reopen["available"], true);
    let reopen_expected: augustus_core::PolicyExpectation =
        serde_json::from_value(reopen["args"]["expected"].clone()).unwrap();
    assert_eq!(reopen_expected.previous_started_on, None);
    assert_eq!(
        reopen_expected.earliest_revoke_on,
        earliest.checked_add_months(12)
    );
    assert_eq!(reopen_expected.balance_before, 1);
    assert_eq!(reopen_expected.charge_now, 1);
    assert_eq!(reopen_expected.monthly_after, 1);
    SessionEvents::default()
        .execute(
            &mut world,
            &simulation,
            Some("FRA"),
            "set_policy",
            reopen["args"].as_object().unwrap(),
        )
        .unwrap();
    assert_eq!(world.country("FRA").unwrap().policies().revision(), 4);
    assert_eq!(world.country("FRA").unwrap().monarch_power.adm, 0);
    let shortfall = policy_view(&session_read(&world, &simulation, Some("FRA")));
    assert_eq!(shortfall.revision, 4);
    let shortfall_plan = shortfall.monthly.as_ref().unwrap();
    assert_eq!(shortfall_plan.charge_total, 0);
    assert_eq!(shortfall_plan.raw_monthly_total, 1);
    assert_eq!(
        shortfall_plan
            .planned_stops
            .iter()
            .map(|stop| (stop.policy_id.as_str(), stop.reason))
            .collect::<Vec<_>>(),
        [("first_monopoly_act", PolicyChangeReason::Insufficient)]
    );
    let shortfall_adm = shortfall_plan.kind(MonarchPowerKind::Adm);
    assert_eq!(shortfall_adm.charge, 0);
    assert_eq!(shortfall_adm.balance_before, 0);
    assert_eq!(shortfall_adm.balance_after, 0);
    assert!(
        shortfall_adm
            .items
            .iter()
            .any(|item| item.policy_id == "first_monopoly_act" && !item.kept)
    );
    assert!(
        shortfall_adm
            .items
            .iter()
            .any(|item| item.policy_id == "first_tax_act" && item.kept && item.free)
    );
    let next_shortfall_month = next_month_start(earliest);
    let shortfall_days = days_until(earliest, next_shortfall_month);
    let mut shortfall_sink = EventSink::for_commit();
    let advanced = simulation.advance_days_with_events(
        &mut world,
        shortfall_days,
        Some("FRA"),
        Some(&mut shortfall_sink),
    );
    assert_eq!(advanced.days, shortfall_days);
    assert_eq!(simulation.clock().date(), next_shortfall_month);
    let stopped: Vec<_> = shortfall_sink
        .drain()
        .filter(|event| matches!(event.kind, EventKind::PolicyChanged { .. }))
        .collect();
    assert_eq!(stopped.len(), 1);
    assert_eq!(
        stopped[0].kind,
        EventKind::PolicyChanged {
            country: "FRA".into(),
            policy_id: "first_monopoly_act".into(),
            active: false,
            reason: PolicyChangeReason::Insufficient,
        }
    );
    assert_eq!(world.country("FRA").unwrap().policies().revision(), 5);
    assert_eq!(
        world
            .country("FRA")
            .unwrap()
            .policies()
            .active()
            .keys()
            .cloned()
            .collect::<Vec<_>>(),
        ["first_tax_act"]
    );
    let settled = policy_view(&session_read(&world, &simulation, Some("FRA")));
    assert_eq!(settled.revision, 5);
    assert_eq!(settled.status, PolicyStatus::Active);
    assert_eq!(settled.capacity.as_ref().unwrap().total_used, 1);
    assert_eq!(settled.monthly.as_ref().unwrap().charge_total, 0);
    assert!(settled.monthly.as_ref().unwrap().planned_stops.is_empty());
    let stopped_entry = policy_entry(&settled, "first_monopoly_act");
    assert!(!stopped_entry.active);
    assert_eq!(stopped_entry.started_on, None);
    assert_eq!(stopped_entry.earliest_revoke_on, None);
    assert!(stopped_entry.enable.available);
}

#[test]
fn set_policy_decode_rejects_malformed_and_foreign_inputs() {
    use augustus_core::debug::protocol::command_args::decode;

    let (mut world, mut simulation, _start) = policy_world();
    complete_policy_groups(&mut world, &mut simulation, "FRA");
    let valid_args = {
        let menu = session_read(&world, &simulation, Some("FRA"))
            .legal("policies", &Map::new())
            .unwrap();
        legal_policy_action(&menu, "first_monopoly_act", true)["args"]
            .as_object()
            .unwrap()
            .clone()
    };
    let decoded = decode("set_policy", &valid_args, "FRA").unwrap();
    let Command::SetPolicy {
        country,
        policy_id,
        active,
        expected,
    } = decoded
    else {
        panic!("expected SetPolicy");
    };
    assert_eq!(country, "FRA");
    assert_eq!(policy_id, "first_monopoly_act");
    assert!(active);
    assert_eq!(
        expected,
        serde_json::from_value::<augustus_core::PolicyExpectation>(valid_args["expected"].clone())
            .unwrap()
    );
    assert_eq!(
        decode("set_policy", &valid_args, "FRA")
            .unwrap()
            .actor_country(),
        "FRA"
    );
    let mut same_country = valid_args.clone();
    same_country.insert("country".into(), json!("FRA"));
    assert_eq!(
        decode("set_policy", &same_country, "FRA")
            .unwrap()
            .actor_country(),
        "FRA"
    );
    assert_eq!(
        decode("set_policy", &valid_args, "ENG")
            .unwrap()
            .actor_country(),
        "ENG"
    );

    let mut missing_expected = valid_args.clone();
    missing_expected.remove("expected");
    let mut missing_policy_id = valid_args.clone();
    missing_policy_id.remove("policy_id");
    let mut missing_active = valid_args.clone();
    missing_active.remove("active");
    let mut bad_policy_id_type = valid_args.clone();
    bad_policy_id_type.insert("policy_id".into(), json!(7));
    let mut empty_policy_id = valid_args.clone();
    empty_policy_id.insert("policy_id".into(), json!(" "));
    let mut padded_policy_id = valid_args.clone();
    padded_policy_id.insert("policy_id".into(), json!(" first_monopoly_act"));
    let mut bad_active_number = valid_args.clone();
    bad_active_number.insert("active".into(), json!(1));
    let mut bad_active_string = valid_args.clone();
    bad_active_string.insert("active".into(), json!("true"));
    let mut expected_null = valid_args.clone();
    expected_null.insert("expected".into(), Value::Null);
    let mut expected_string = valid_args.clone();
    expected_string.insert("expected".into(), json!("valid"));
    let mut expected_array = valid_args.clone();
    expected_array.insert("expected".into(), json!([]));
    let mut expected_empty_object = valid_args.clone();
    expected_empty_object.insert("expected".into(), json!({}));
    let mut extra_target = valid_args.clone();
    extra_target.insert("target".into(), json!("ENG"));
    let mut extra_level = valid_args.clone();
    extra_level.insert("level".into(), json!(2));
    let mut extra_tag = valid_args.clone();
    extra_tag.insert("tag".into(), json!("ENG"));
    let mut extra_available = valid_args.clone();
    extra_available.insert("available".into(), json!(true));
    let mut bad_country_type = valid_args.clone();
    bad_country_type.insert("country".into(), json!(5));
    let mut expected_extra = valid_args.clone();
    expected_extra["expected"]
        .as_object_mut()
        .unwrap()
        .insert("cost".into(), json!(0));
    let mut expected_available = valid_args.clone();
    expected_available["expected"]
        .as_object_mut()
        .unwrap()
        .insert("available".into(), json!(true));
    for (label, args, code) in [
        (
            "missing expected",
            missing_expected,
            "command.invalid_argument",
        ),
        (
            "missing policy_id",
            missing_policy_id,
            "command.invalid_argument",
        ),
        ("missing active", missing_active, "command.invalid_argument"),
        (
            "policy_id type",
            bad_policy_id_type,
            "command.invalid_argument",
        ),
        (
            "empty policy_id",
            empty_policy_id,
            "command.invalid_argument",
        ),
        (
            "padded policy_id",
            padded_policy_id,
            "command.invalid_argument",
        ),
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
        (
            "expected empty object",
            expected_empty_object,
            "command.invalid_argument",
        ),
        ("extra target", extra_target, "command.invalid_argument"),
        ("extra level", extra_level, "command.invalid_argument"),
        ("extra tag", extra_tag, "command.invalid_argument"),
        (
            "extra available",
            extra_available,
            "command.invalid_argument",
        ),
        (
            "bad country type",
            bad_country_type,
            "command.invalid_argument",
        ),
        (
            "expected extra cost",
            expected_extra,
            "command.invalid_argument",
        ),
        (
            "expected extra available",
            expected_available,
            "command.invalid_argument",
        ),
    ] {
        assert_eq!(
            protocol_error_code(&mut world, &simulation, Some("FRA"), "set_policy", &args),
            code,
            "{label}"
        );
    }
    let mut foreign_country = valid_args.clone();
    foreign_country.insert("country".into(), json!("ENG"));
    assert_eq!(
        protocol_error_code(
            &mut world,
            &simulation,
            Some("FRA"),
            "set_policy",
            &foreign_country,
        ),
        "policy.invalid_scope"
    );

    for field in [
        "policy_id",
        "active",
        "date",
        "revision",
        "power",
        "previous_started_on",
        "limit",
        "free",
        "used",
        "total_limit",
        "total_used",
        "balance_before",
        "charge_now",
        "monthly_after",
        "earliest_revoke_on",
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
                "set_policy",
                &missing_field,
            ),
            "command.invalid_argument",
            "missing expected.{field}"
        );
    }
    for field in [
        "revision",
        "limit",
        "free",
        "used",
        "total_limit",
        "total_used",
        "balance_before",
        "charge_now",
        "monthly_after",
    ] {
        let mut string_number = valid_args.clone();
        string_number["expected"][field] = json!("1");
        assert_eq!(
            protocol_error_code(
                &mut world,
                &simulation,
                Some("FRA"),
                "set_policy",
                &string_number,
            ),
            "command.invalid_argument",
            "string number expected.{field}"
        );
        let mut negative_number = valid_args.clone();
        negative_number["expected"][field] = json!(-1);
        assert_eq!(
            protocol_error_code(
                &mut world,
                &simulation,
                Some("FRA"),
                "set_policy",
                &negative_number,
            ),
            "command.invalid_argument",
            "negative expected.{field}"
        );
    }
    for (field, value, label) in [
        ("policy_id", json!(5), "expected.policy_id number"),
        ("policy_id", json!(""), "expected.policy_id empty"),
        ("active", json!(1), "expected.active number"),
        ("date", json!(14441111), "expected.date number"),
        ("date", json!("1444.13.11"), "expected.date invalid"),
        ("date", Value::Null, "expected.date null"),
        ("power", json!(5), "expected.power number"),
        ("power", json!("ECO"), "expected.power invalid"),
        ("power", Value::Null, "expected.power null"),
        (
            "previous_started_on",
            json!(5),
            "expected.previous_started_on number",
        ),
        (
            "previous_started_on",
            json!("1444.13.11"),
            "expected.previous_started_on invalid",
        ),
        (
            "earliest_revoke_on",
            json!(5),
            "expected.earliest_revoke_on number",
        ),
        (
            "earliest_revoke_on",
            json!("not-a-date"),
            "expected.earliest_revoke_on invalid",
        ),
        ("limit", json!(4.5), "expected.limit float"),
        ("limit", json!(4_294_967_296u64), "expected.limit overflow"),
        ("charge_now", json!(1.0), "expected.charge_now float"),
        (
            "balance_before",
            json!(true),
            "expected.balance_before bool",
        ),
        ("revision", json!({"n": 0}), "expected.revision object"),
        ("free", json!(null), "expected.free null"),
    ] {
        let mut bad_field = valid_args.clone();
        bad_field["expected"][field] = value;
        assert_eq!(
            protocol_error_code(
                &mut world,
                &simulation,
                Some("FRA"),
                "set_policy",
                &bad_field,
            ),
            "command.invalid_argument",
            "{label}"
        );
    }
    assert_eq!(world.country("FRA").unwrap().policies().revision(), 0);
    assert_eq!(world.country("FRA").unwrap().monarch_power.adm, 599);

    // 结构合法但外层与 expected 的 ID/方向不一致：规则层给 stale_quote 且不改状态。
    let mut mismatched_id = valid_args.clone();
    mismatched_id["policy_id"] = json!("first_tax_act");
    let mut mismatched_active = valid_args.clone();
    mismatched_active["active"] = json!(false);
    let mut unknown_policy = valid_args.clone();
    unknown_policy["policy_id"] = json!("ghost_policy");
    unknown_policy["expected"]["policy_id"] = json!("ghost_policy");
    for (label, args, expected_code) in [
        ("outer mismatch id", &mismatched_id, "policy.stale_quote"),
        (
            "outer mismatch active",
            &mismatched_active,
            "policy.stale_quote",
        ),
        ("unknown policy", &unknown_policy, "policy.unknown"),
    ] {
        assert!(
            decode("set_policy", args, "FRA").is_ok(),
            "{label} should decode structurally"
        );
        assert_eq!(
            protocol_error_code(&mut world, &simulation, Some("FRA"), "set_policy", args,),
            expected_code,
            "{label}"
        );
    }
    assert_eq!(world.country("FRA").unwrap().policies().revision(), 0);
    assert_eq!(world.country("FRA").unwrap().monarch_power.adm, 599);
    assert!(world.country("FRA").unwrap().policies().active().is_empty());
}

#[test]
fn policy_private_sources_are_reprojected_and_seat_projection_stays_own_only() {
    let (mut world, mut simulation, _start) = policy_world();
    complete_policy_groups(&mut world, &mut simulation, "FRA");
    let modifier_args = Map::from_iter([("key".to_owned(), json!("global_tax_modifier"))]);
    let foreign_args = Map::from_iter([
        ("key".to_owned(), json!("global_tax_modifier")),
        ("tag".to_owned(), json!("FRA")),
    ]);
    let own_province_args = Map::from_iter([
        ("key".to_owned(), json!("global_tax_modifier")),
        ("province_id".to_owned(), json!(1)),
    ]);
    let own_province_before = session_read(&world, &simulation, Some("FRA"))
        .query("modifiers", &own_province_args)
        .unwrap();
    assert_eq!(own_province_before["restricted"], false);
    let own_before = session_read(&world, &simulation, Some("FRA"))
        .query("modifiers", &modifier_args)
        .unwrap();
    assert_eq!(own_before["restricted"], false);
    assert!(own_before.to_string().contains("economic_idea"));
    assert!(!own_before.to_string().contains("policy"));
    let foreign_before = session_read(&world, &simulation, Some("ENG"))
        .query("modifiers", &foreign_args)
        .unwrap();
    assert_eq!(foreign_before["restricted"], true);
    assert!(foreign_before.to_string().contains("economic_idea"));
    assert!(!foreign_before.to_string().contains("policy"));
    let observer_before = session_read(&world, &simulation, None)
        .query("modifiers", &foreign_args)
        .unwrap();
    assert_eq!(observer_before, foreign_before);
    let province_foreign_before = session_read(&world, &simulation, Some("ENG"))
        .query("modifiers", &own_province_args)
        .unwrap();
    assert_eq!(province_foreign_before["restricted"], true);
    assert!(!province_foreign_before.to_string().contains("policy"));
    let province_observer_before = session_read(&world, &simulation, None)
        .query("modifiers", &own_province_args)
        .unwrap();
    assert_eq!(province_observer_before, province_foreign_before);

    // 本国启用政策后：本国明细带私有政策来源，他国与观察者输出逐字不变。
    let enable_args = {
        let menu = session_read(&world, &simulation, Some("FRA"))
            .legal("policies", &Map::new())
            .unwrap();
        legal_policy_action(&menu, "first_tax_act", true)["args"]
            .as_object()
            .unwrap()
            .clone()
    };
    SessionEvents::default()
        .execute(
            &mut world,
            &simulation,
            Some("FRA"),
            "set_policy",
            &enable_args,
        )
        .unwrap();
    let own_after = session_read(&world, &simulation, Some("FRA"))
        .query("modifiers", &modifier_args)
        .unwrap();
    assert_eq!(own_after["restricted"], false);
    assert!(own_after.to_string().contains("first_tax_act"));
    assert!(own_after.to_string().contains("policy"));
    assert_ne!(own_after, own_before);
    let foreign_after = session_read(&world, &simulation, Some("ENG"))
        .query("modifiers", &foreign_args)
        .unwrap();
    assert_eq!(foreign_after, foreign_before);
    assert_eq!(foreign_after["restricted"], true);
    assert!(!foreign_after.to_string().contains("first_tax_act"));
    let observer_after = session_read(&world, &simulation, None)
        .query("modifiers", &foreign_args)
        .unwrap();
    assert_eq!(observer_after, foreign_before);
    let own_province_after = session_read(&world, &simulation, Some("FRA"))
        .query("modifiers", &own_province_args)
        .unwrap();
    assert_eq!(own_province_after["restricted"], false);
    assert!(own_province_after.to_string().contains("first_tax_act"));
    assert!(own_province_after.to_string().contains("policy"));
    assert_ne!(own_province_after, own_province_before);
    let province_foreign_after = session_read(&world, &simulation, Some("ENG"))
        .query("modifiers", &own_province_args)
        .unwrap();
    assert_eq!(province_foreign_after, province_foreign_before);
    let province_observer_after = session_read(&world, &simulation, None)
        .query("modifiers", &own_province_args)
        .unwrap();
    assert_eq!(province_observer_after, province_foreign_before);
    let province_own_eng = session_read(&world, &simulation, Some("ENG"))
        .query(
            "modifiers",
            &Map::from_iter([
                ("key".to_owned(), json!("global_tax_modifier")),
                ("province_id".to_owned(), json!(4)),
            ]),
        )
        .unwrap();
    assert_eq!(province_own_eng["restricted"], false);
    assert!(!province_own_eng.to_string().contains("first_tax_act"));
    let province_foreign_on_eng = session_read(&world, &simulation, Some("FRA"))
        .query(
            "modifiers",
            &Map::from_iter([
                ("key".to_owned(), json!("global_tax_modifier")),
                ("province_id".to_owned(), json!(4)),
            ]),
        )
        .unwrap();
    assert_eq!(province_foreign_on_eng["restricted"], true);
    assert!(
        !province_foreign_on_eng
            .to_string()
            .contains("first_tax_act")
    );

    // 席位同步投影：政策私行只进入本国 own 行；他国基线/增量与观察者基线不含私有内容。
    let source_start = POLICY_OPENING.start_date();
    let mut source = POLICY_OPENING.state().clone();
    let mut source_simulation = Simulation::new(source_start);
    complete_policy_groups(&mut source, &mut source_simulation, "FRA");
    let source_enable = {
        let menu = session_read(&source, &source_simulation, Some("FRA"))
            .legal("policies", &Map::new())
            .unwrap();
        legal_policy_action(&menu, "first_tax_act", true)["args"]
            .as_object()
            .unwrap()
            .clone()
    };
    SessionEvents::default()
        .execute(
            &mut source,
            &source_simulation,
            Some("FRA"),
            "set_policy",
            &source_enable,
        )
        .unwrap();
    let humans = ["FRA", "ENG"];
    let no_events: [augustus_core::SimulationEvent; 0] = [];
    let fra_sight = source.visibility_for(Some("FRA"));
    let eng_sight = source.visibility_for(Some("ENG"));
    let observer_sight = source.visibility_for(None);
    let (fra_base, mut fra_snapshot) = source.extract_seat_baseline(
        SeatSyncTarget::Country("FRA".into()),
        &fra_sight,
        SeatFrame {
            date: source_start,
            humans: &humans,
            events: &no_events,
        },
    );
    let (eng_base, mut eng_snapshot) = source.extract_seat_baseline(
        SeatSyncTarget::Country("ENG".into()),
        &eng_sight,
        SeatFrame {
            date: source_start,
            humans: &humans,
            events: &no_events,
        },
    );
    let (observer_base, _observer_snapshot) = source.extract_seat_baseline(
        SeatSyncTarget::Observer { focus: None },
        &observer_sight,
        SeatFrame {
            date: source_start,
            humans: &humans,
            events: &no_events,
        },
    );
    let fra_own_base = fra_base
        .initial
        .own
        .as_ref()
        .unwrap()
        .policies
        .as_ref()
        .expect("own policies baseline");
    assert_eq!(fra_own_base.revision(), 1);
    assert!(fra_own_base.active().contains_key("first_tax_act"));
    let eng_own_base = eng_base
        .initial
        .own
        .as_ref()
        .unwrap()
        .policies
        .as_ref()
        .expect("own policies baseline is complete even when empty");
    assert_eq!(eng_own_base.revision(), 0);
    assert!(eng_own_base.active().is_empty());
    assert!(observer_base.initial.own.is_none());
    for baseline in [&fra_base, &eng_base] {
        let countries = serde_json::to_value(&baseline.initial.countries).unwrap();
        for (tag, fields) in countries.as_object().unwrap() {
            assert!(fields.get("policies").is_none(), "{tag}");
            assert!(fields.get("active").is_none(), "{tag}");
        }
    }
    let eng_base_text = serde_json::to_string(&eng_base).unwrap();
    assert!(!eng_base_text.contains("first_tax_act"));
    assert!(!eng_base_text.contains("first_monopoly_act"));
    assert!(
        !serde_json::to_string(&observer_base)
            .unwrap()
            .contains("first_tax_act")
    );

    // 源世界再启用第二项：ENG 席位增量不携带 FRA 私行，FRA 席位增量携带新修订。
    let source_second = {
        let menu = session_read(&source, &source_simulation, Some("FRA"))
            .legal("policies", &Map::new())
            .unwrap();
        legal_policy_action(&menu, "first_monopoly_act", true)["args"]
            .as_object()
            .unwrap()
            .clone()
    };
    SessionEvents::default()
        .execute(
            &mut source,
            &source_simulation,
            Some("FRA"),
            "set_policy",
            &source_second,
        )
        .unwrap();
    let source_log = source.change_log().clone();
    let eng_delta = source.extract_seat_delta(
        &mut eng_snapshot,
        SeatFrame {
            date: source_start,
            humans: &humans,
            events: &no_events,
        },
        &source_log,
        None,
    );
    assert!(eng_delta.own.is_none());
    let eng_delta_text = serde_json::to_string(&eng_delta).unwrap();
    assert!(!eng_delta_text.contains("first_tax_act"));
    assert!(!eng_delta_text.contains("first_monopoly_act"));
    assert!(!eng_delta_text.contains("policies"));
    let fra_delta = source.extract_seat_delta(
        &mut fra_snapshot,
        SeatFrame {
            date: source_start,
            humans: &humans,
            events: &no_events,
        },
        &source_log,
        None,
    );
    let fra_own_delta = fra_delta
        .own
        .as_ref()
        .unwrap()
        .policies
        .as_ref()
        .expect("own policies delta");
    assert_eq!(fra_own_delta.revision(), 2);
    assert!(fra_own_delta.active().contains_key("first_tax_act"));
    assert!(fra_own_delta.active().contains_key("first_monopoly_act"));

    // 镜像验证：他国席位与观察基线清除 FRA 政策；切到 FRA 席位后恢复并跟随增量。
    let mirror_opening = policy_opening();
    let mut mirror = mirror_opening.state().clone();
    mirror
        .apply_authoritative_baseline(mirror_opening.state(), &eng_base)
        .unwrap();
    assert!(mirror.country("FRA").unwrap().policies().is_empty());
    mirror
        .apply_authoritative_patch(mirror_opening.state(), &eng_delta)
        .unwrap();
    assert!(mirror.country("FRA").unwrap().policies().is_empty());
    mirror
        .apply_authoritative_baseline(mirror_opening.state(), &fra_base)
        .unwrap();
    assert_eq!(
        mirror
            .country("FRA")
            .unwrap()
            .policies()
            .active()
            .keys()
            .cloned()
            .collect::<Vec<_>>(),
        ["first_tax_act"]
    );
    assert!(mirror.country("ENG").unwrap().policies().is_empty());
    mirror
        .apply_authoritative_patch(mirror_opening.state(), &fra_delta)
        .unwrap();
    assert_eq!(
        mirror
            .country("FRA")
            .unwrap()
            .policies()
            .active()
            .keys()
            .cloned()
            .collect::<Vec<_>>(),
        ["first_monopoly_act", "first_tax_act"]
    );
    assert!(mirror.country("ENG").unwrap().policies().is_empty());
    let mirror_view = policy_view(&session_read(
        &mirror,
        &Simulation::new(source_start),
        Some("FRA"),
    ));
    assert_eq!(mirror_view.revision, 2);
    assert_eq!(mirror_view.capacity.as_ref().unwrap().total_used, 2);
    let source_view = policy_view(&session_read(&source, &source_simulation, Some("FRA")));
    assert_eq!(mirror_view.revision, source_view.revision);
    assert_eq!(
        mirror_view
            .policies
            .iter()
            .map(|policy| (policy.id.as_str(), policy.active))
            .collect::<Vec<_>>(),
        source_view
            .policies
            .iter()
            .map(|policy| (policy.id.as_str(), policy.active))
            .collect::<Vec<_>>()
    );
    mirror
        .apply_authoritative_baseline(mirror_opening.state(), &eng_base)
        .unwrap();
    assert!(mirror.country("FRA").unwrap().policies().is_empty());
}

#[test]
fn real_mcp_process_runs_policy_query_and_monthly_settlement_chain() {
    let directory = tempdir().unwrap();
    write_policy_mod(&directory.path().join("mod"));
    let manifest = directory.path().join("overlays.json");
    fs::write(
        &manifest,
        serde_json::to_vec(&json!([{
            "id": "mod:policy_query_mcp_fixture",
            "kind": "mod",
            "root": "mod",
            "replace_paths": []
        }]))
        .unwrap(),
    )
    .unwrap();
    let save_path = directory.path().join("policy_chain.json");
    let mut client = McpClient::spawn_debug();
    let initialized = client.request(
        "initialize",
        json!({
            "protocolVersion": "2025-06-18",
            "capabilities": {},
            "clientInfo": {"name": "policy-query-test", "version": "1.0"}
        }),
    );
    assert!(initialized.get("protocolVersion").is_some());
    client.notify("notifications/initialized", json!({}));

    let tools = client.request("tools/list", json!({}));
    let tools = tools["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 13);
    let description = |name: &str| -> String {
        tools.iter().find(|tool| tool["name"] == name).unwrap()["description"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    assert!(description("query_state").contains("policies"));
    assert!(description("query_state").contains("restricted"));
    assert!(description("legal_actions").contains("policies"));
    assert!(description("execute_command").contains("set_policy"));
    let tool_names: Vec<_> = tools
        .iter()
        .map(|tool| tool["name"].as_str().unwrap())
        .collect();
    assert!(!tool_names.iter().any(|name| {
        name.contains("cash")
            || name.contains("power")
            || name.contains("balance")
            || name.contains("policy")
    }));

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
    assert_eq!(start["data"]["mode"], "headless");
    assert_eq!(start["data"]["country"], "FRA");
    assert_eq!(start["data"]["debug_enabled"], true);
    let start = GameDate::new(1444, 11, 11).unwrap();

    let initial = client.call("query_state", json!({"kind": "policies", "args": {}}));
    assert_eq!(initial["ok"], true, "{initial}");
    let initial_view = &initial["data"];
    assert_eq!(initial_view["country"], "FRA");
    assert_eq!(initial_view["status"], "active");
    assert!(initial_view["block"].is_null());
    assert_eq!(initial_view["read_only"], false);
    assert_eq!(initial_view["can_submit"], true);
    assert_eq!(initial_view["revision"], 0);
    assert_eq!(initial_view["capacity"]["base_possible"], 3);
    assert_eq!(initial_view["capacity"]["base_free"], 1);
    assert_eq!(initial_view["capacity"]["free_base_source"], "base_free");
    assert_eq!(initial_view["capacity"]["alternative_free"], 1);
    assert_eq!(initial_view["capacity"]["total_limit"], 5);
    assert_eq!(initial_view["capacity"]["monthly_cost"], 1);
    assert_eq!(initial_view["capacity"]["minimum_years"], 1);
    assert_eq!(initial_view["capacity"]["total_used"], 0);
    assert_eq!(initial_view["monthly"]["charge_total"], 0);
    assert!(initial_view["policies"].as_array().unwrap().is_empty());
    assert!(
        initial_view["catalog"]["parameter_gaps"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert!(
        !initial_view["catalog"]["gaps"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    let initial_country = client.call("query_state", json!({"kind": "country", "args": {}}));
    assert_eq!(initial_country["ok"], true, "{initial_country}");
    let initial_summary = &initial_country["data"]["policies"];
    assert_eq!(initial_summary["country"], "FRA");
    assert_eq!(initial_summary["status"], "active");
    assert_eq!(initial_summary["revision"], 0);
    assert_eq!(initial_summary["active_count"], 0);
    assert_eq!(initial_summary["total_used"], 0);
    assert_eq!(initial_summary["total_limit"], 5);
    assert_eq!(initial_summary["monthly_due"], 0);
    assert_eq!(initial_summary["next_month_charge"], 0);
    assert_eq!(initial_summary["planned_stop_count"], 0);
    let summary_text = initial_summary.to_string();
    assert!(!summary_text.contains("first_tax_act"));
    assert!(!summary_text.contains("expected"));
    let foreign_country = client.call(
        "query_state",
        json!({"kind": "country", "args": {"tag": "ENG"}}),
    );
    assert_eq!(foreign_country["ok"], true, "{foreign_country}");
    assert!(foreign_country["data"].get("policies").is_none());
    assert_eq!(
        client.call(
            "query_state",
            json!({"kind": "policies", "args": {"tag": "ENG"}})
        )["code"],
        "query.invalid_argument"
    );
    assert_eq!(
        client.call(
            "query_state",
            json!({"kind": "policies", "args": {"policy_id": "first_tax_act"}})
        )["code"],
        "query.invalid_argument"
    );

    // 真实调试资金与理念选择/购买链：先只选组，验证 ideas_incomplete 阻断。
    for kind in ["adm", "dip", "mil"] {
        let powered = client.call(
            "debug_exec",
            json!({"kind": "add_power", "args": {"kind": kind, "amount": 999}}),
        );
        assert_eq!(powered["ok"], true, "{powered}");
    }
    for group in ["trade_ideas", "economic_ideas"] {
        let selected = client.call(
            "execute_command",
            json!({"kind": "select_idea_group", "args": {"group": group}}),
        );
        assert_eq!(selected["ok"], true, "{selected}");
    }
    let selected_view = client.call("query_state", json!({"kind": "policies", "args": {}}));
    assert_eq!(selected_view["ok"], true, "{selected_view}");
    assert_eq!(selected_view["data"]["revision"], 0);
    assert_eq!(
        selected_view["data"]["policies"].as_array().unwrap().len(),
        7
    );
    assert!(!selected_view.to_string().contains("broken_effect_policy"));
    assert!(!selected_view.to_string().contains("unmapped_policy_act"));
    assert!(!selected_view.to_string().contains("disabled_missing_power"));
    assert!(!selected_view.to_string().contains("quality_gate_act"));
    assert!(!selected_view.to_string().contains(ROOT));
    for expected in ["first_tax_act", "first_monopoly_act"] {
        let entry = selected_view["data"]["policies"]
            .as_array()
            .unwrap()
            .iter()
            .find(|policy| policy["id"] == expected)
            .unwrap();
        assert_eq!(entry["enable"]["block"], "ideas_incomplete");
        assert_eq!(entry["enable"]["available"], false);
        assert!(entry["enable"]["expected"].is_object());
    }
    let selected_legal = client.call("legal_actions", json!({"scope": "policies", "args": {}}));
    assert_eq!(selected_legal["ok"], true, "{selected_legal}");
    let selected_actions = selected_legal["data"]["actions"].as_array().unwrap();
    assert_eq!(selected_actions.len(), 14);
    let incomplete = legal_policy_action(&selected_legal["data"], "first_tax_act", true);
    assert_eq!(incomplete["available"], false);
    assert_eq!(incomplete["error_code"], "policy.ideas_incomplete");
    let rejected = client.call(
        "execute_command",
        json!({"kind": incomplete["kind"], "args": incomplete["args"]}),
    );
    assert_eq!(rejected["ok"], false, "{rejected}");
    assert_eq!(rejected["code"], "policy.ideas_incomplete");

    for (group, idea) in [
        ("trade_ideas", "trade_idea"),
        ("economic_ideas", "economic_idea"),
    ] {
        let bought = client.call(
            "execute_command",
            json!({
                "kind": "buy_idea",
                "args": {"group": group, "idea": idea, "quoted_cost": 400}
            }),
        );
        assert_eq!(bought["ok"], true, "{bought}");
    }
    let funded_country = client.call("query_state", json!({"kind": "country", "args": {}}));
    assert_eq!(funded_country["data"]["monarch_power"]["adm"], 599);
    assert_eq!(funded_country["data"]["monarch_power"]["dip"], 599);
    assert_eq!(funded_country["data"]["monarch_power"]["mil"], 999);

    let ready = client.call("query_state", json!({"kind": "policies", "args": {}}));
    assert_eq!(ready["ok"], true, "{ready}");
    assert_eq!(ready["data"]["status"], "active");
    assert_eq!(ready["data"]["revision"], 0);
    assert_eq!(ready["data"]["policies"].as_array().unwrap().len(), 7);
    let ready_legal = client.call("legal_actions", json!({"scope": "policies", "args": {}}));
    assert_eq!(ready_legal["ok"], true, "{ready_legal}");
    assert_eq!(ready_legal["data"]["scope"], "policies");
    let ready_actions = ready_legal["data"]["actions"].as_array().unwrap();
    assert_eq!(ready_actions.len(), 14);
    for action in ready_actions {
        assert_eq!(action["kind"], "set_policy");
        let active = action["args"]["active"].as_bool().unwrap();
        assert_eq!(action["available"], active);
        if active {
            assert_eq!(action["error_code"], Value::Null);
            assert!(action["args"]["expected"].is_object());
            assert_eq!(
                action["args"]["expected"]["policy_id"],
                action["args"]["policy_id"]
            );
            assert_eq!(action["args"]["expected"]["active"], true);
            assert_eq!(action["quote"]["expected"], action["args"]["expected"]);
        } else {
            assert_eq!(action["error_code"], "policy.not_active");
            assert_eq!(action["quote"]["block"], "not_active");
        }
    }
    let filtered_invisible = client.call(
        "legal_actions",
        json!({"scope": "policies", "args": {"policy_id": "quality_gate_act"}}),
    );
    assert_eq!(filtered_invisible["ok"], true, "{filtered_invisible}");
    let invisible = legal_policy_action(&filtered_invisible["data"], "quality_gate_act", true);
    assert_eq!(invisible["available"], false);
    assert_eq!(invisible["error_code"], "policy.not_visible");
    assert_eq!(invisible["quote"]["block"], "not_visible");
    let filtered_unknown = client.call(
        "legal_actions",
        json!({"scope": "policies", "args": {"policy_id": "ghost_policy"}}),
    );
    assert_eq!(filtered_unknown["ok"], true, "{filtered_unknown}");
    let unknown_actions = filtered_unknown["data"]["actions"].as_array().unwrap();
    assert_eq!(unknown_actions.len(), 2);
    for action in unknown_actions {
        assert_eq!(action["error_code"], "policy.unknown");
        assert!(action["args"].get("expected").is_none());
        assert!(action["quote"]["expected"].is_null());
    }
    assert_eq!(
        client.call(
            "legal_actions",
            json!({"scope": "policies", "args": {"tag": "ENG"}})
        )["code"],
        "legal.invalid_argument"
    );

    let enable_tax = legal_policy_action(&ready_legal["data"], "first_tax_act", true);
    let enable_tax_expected: augustus_core::PolicyExpectation =
        serde_json::from_value(enable_tax["args"]["expected"].clone()).unwrap();
    assert_eq!(enable_tax_expected.balance_before, 599);
    assert_eq!(enable_tax_expected.charge_now, 0);
    assert_eq!(enable_tax_expected.monthly_after, 0);
    let enable_tax_args = enable_tax["args"].clone();
    let enabled_tax = client.call(
        "execute_command",
        json!({"kind": enable_tax["kind"], "args": enable_tax_args}),
    );
    assert_eq!(enabled_tax["ok"], true, "{enabled_tax}");
    let delta = enabled_tax["events_delta"].as_array().unwrap();
    assert_eq!(delta.len(), 1, "{enabled_tax}");
    assert_eq!(delta[0]["kind"]["type"], "policy_changed");
    assert_eq!(delta[0]["kind"]["country"], "FRA");
    assert_eq!(delta[0]["kind"]["policy_id"], "first_tax_act");
    assert_eq!(delta[0]["kind"]["active"], true);
    assert_eq!(delta[0]["kind"]["reason"], "manual");

    let polled = client.call(
        "poll_events",
        json!({
            "since_seq": 0,
            "since_ai_seq": 0,
            "country": "FRA",
            "types": ["policy_changed"]
        }),
    );
    assert_eq!(polled["ok"], true, "{polled}");
    let polled_events = polled["events_delta"].as_array().unwrap();
    assert_eq!(polled_events.len(), 1, "{polled}");
    assert_eq!(polled_events[0]["kind"]["type"], "policy_changed");
    assert_eq!(polled_events[0]["kind"]["country"], "FRA");
    assert_eq!(polled_events[0]["kind"]["policy_id"], "first_tax_act");
    assert_eq!(polled_events[0]["kind"]["active"], true);
    assert_eq!(polled_events[0]["kind"]["reason"], "manual");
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
            "types": ["policy_changed"]
        }),
    );
    assert!(foreign_poll["events_delta"].as_array().unwrap().is_empty());

    let after_tax = client.call("query_state", json!({"kind": "policies", "args": {}}));
    assert_eq!(after_tax["ok"], true, "{after_tax}");
    let after_tax_view = &after_tax["data"];
    assert_eq!(after_tax_view["revision"], 1);
    assert_eq!(after_tax_view["capacity"]["total_used"], 1);
    let adm_capacity = &after_tax_view["capacity"]["kinds"][0];
    assert_eq!(adm_capacity["kind"], "adm");
    assert_eq!(adm_capacity["used"], 1);
    assert_eq!(adm_capacity["free_used"], 1);
    assert_eq!(adm_capacity["paid_used"], 0);
    assert_eq!(adm_capacity["monthly_due"], 0);
    assert_eq!(after_tax_view["monthly"]["charge_total"], 0);
    let active_tax = after_tax_view["policies"]
        .as_array()
        .unwrap()
        .iter()
        .find(|policy| policy["id"] == "first_tax_act")
        .unwrap();
    assert_eq!(active_tax["active"], true);
    assert_eq!(active_tax["started_on"], "1444.11.11");
    assert_eq!(active_tax["earliest_revoke_on"], "1445.11.11");
    assert_eq!(active_tax["enable"]["block"], "already_active");
    assert_eq!(active_tax["disable"]["block"], "locked");
    let country_after_tax = client.call("query_state", json!({"kind": "country", "args": {}}));
    assert_eq!(country_after_tax["data"]["monarch_power"]["adm"], 599);
    let replay_tax = client.call(
        "execute_command",
        json!({"kind": "set_policy", "args": enable_tax_args}),
    );
    assert_eq!(replay_tax["ok"], false, "{replay_tax}");
    assert_eq!(replay_tax["code"], "policy.stale_quote");
    let after_tax_legal = client.call("legal_actions", json!({"scope": "policies", "args": {}}));
    let already = legal_policy_action(&after_tax_legal["data"], "first_tax_act", true);
    assert_eq!(already["available"], false);
    assert_eq!(already["error_code"], "policy.already_active");
    let already_result = client.call(
        "execute_command",
        json!({"kind": already["kind"], "args": already["args"]}),
    );
    assert_eq!(already_result["code"], "policy.already_active");
    let locked = legal_policy_action(&after_tax_legal["data"], "first_tax_act", false);
    assert_eq!(locked["available"], false);
    assert_eq!(locked["error_code"], "policy.locked");
    let locked_result = client.call(
        "execute_command",
        json!({"kind": locked["kind"], "args": locked["args"]}),
    );
    assert_eq!(locked_result["code"], "policy.locked");

    // 第二项 ADM 政策占用付费格：扣 1 点当期满，下期计划各字段一致。
    let enable_monopoly = legal_policy_action(&after_tax_legal["data"], "first_monopoly_act", true);
    assert_eq!(enable_monopoly["available"], true);
    let monopoly_expected: augustus_core::PolicyExpectation =
        serde_json::from_value(enable_monopoly["args"]["expected"].clone()).unwrap();
    assert_eq!(monopoly_expected.balance_before, 599);
    assert_eq!(monopoly_expected.charge_now, 1);
    assert_eq!(monopoly_expected.monthly_after, 1);
    assert_eq!(monopoly_expected.previous_started_on, None);
    assert_eq!(
        monopoly_expected.earliest_revoke_on,
        start.checked_add_months(12)
    );
    let enable_monopoly_args = enable_monopoly["args"].clone();
    let enabled_monopoly = client.call(
        "execute_command",
        json!({"kind": enable_monopoly["kind"], "args": enable_monopoly_args}),
    );
    assert_eq!(enabled_monopoly["ok"], true, "{enabled_monopoly}");
    let monopoly_delta = enabled_monopoly["events_delta"].as_array().unwrap();
    assert_eq!(monopoly_delta.len(), 1, "{enabled_monopoly}");
    assert_eq!(monopoly_delta[0]["kind"]["type"], "policy_changed");
    assert_eq!(monopoly_delta[0]["kind"]["policy_id"], "first_monopoly_act");
    assert_eq!(monopoly_delta[0]["kind"]["active"], true);
    assert_eq!(monopoly_delta[0]["kind"]["reason"], "manual");
    let country_after_monopoly = client.call("query_state", json!({"kind": "country", "args": {}}));
    assert_eq!(country_after_monopoly["data"]["monarch_power"]["adm"], 598);
    let after_monopoly = client.call("query_state", json!({"kind": "policies", "args": {}}));
    let after_monopoly_view = &after_monopoly["data"];
    assert_eq!(after_monopoly_view["revision"], 2);
    assert_eq!(after_monopoly_view["capacity"]["total_used"], 2);
    let adm_capacity = &after_monopoly_view["capacity"]["kinds"][0];
    assert_eq!(adm_capacity["used"], 2);
    assert_eq!(adm_capacity["free_used"], 1);
    assert_eq!(adm_capacity["paid_used"], 1);
    assert_eq!(adm_capacity["monthly_due"], 1);
    let monthly_plan = &after_monopoly_view["monthly"];
    assert_eq!(monthly_plan["charge_total"], 1);
    assert_eq!(monthly_plan["raw_monthly_total"], 1);
    assert!(monthly_plan["planned_stops"].as_array().unwrap().is_empty());
    let adm_plan = &monthly_plan["kinds"][0];
    assert_eq!(adm_plan["kind"], "adm");
    assert_eq!(adm_plan["balance_before"], 598);
    assert_eq!(adm_plan["charge"], 1);
    assert_eq!(adm_plan["balance_after"], 597);
    assert_eq!(adm_plan["items"].as_array().unwrap().len(), 2);
    assert_eq!(
        adm_plan["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|item| item["free"] == true)
            .count(),
        1
    );
    for policy_id in ["first_tax_act", "first_monopoly_act"] {
        let entry = after_monopoly_view["policies"]
            .as_array()
            .unwrap()
            .iter()
            .find(|policy| policy["id"] == policy_id)
            .unwrap();
        assert_eq!(entry["active"], true);
        assert_eq!(entry["started_on"], "1444.11.11");
        assert_eq!(entry["earliest_revoke_on"], "1445.11.11");
        assert_eq!(entry["disable"]["block"], "locked");
    }
    let replay_monopoly = client.call(
        "execute_command",
        json!({"kind": "set_policy", "args": enable_monopoly_args}),
    );
    assert_eq!(replay_monopoly["ok"], false, "{replay_monopoly}");
    assert_eq!(replay_monopoly["code"], "policy.stale_quote");

    // 跨月续费：保留两项、修订不变、无政策事件，下期计划按新余额扣 1。
    let next_month = next_month_start(start);
    let to_next_month = days_until(start, next_month);
    let advanced = client.call("advance", json!({"days": to_next_month}));
    assert_eq!(advanced["ok"], true, "{advanced}");
    assert_eq!(advanced["data"]["days"], to_next_month);
    assert_eq!(advanced["data"]["clock"]["date"], "1444.12.1");
    assert!(
        !advanced["events_delta"]
            .as_array()
            .unwrap()
            .iter()
            .any(|event| event["kind"]["type"] == "policy_changed")
    );
    let after_month = client.call("query_state", json!({"kind": "policies", "args": {}}));
    assert_eq!(after_month["ok"], true, "{after_month}");
    let after_month_view = &after_month["data"];
    assert_eq!(after_month_view["revision"], 2);
    assert_eq!(after_month_view["capacity"]["total_used"], 2);
    assert_eq!(after_month_view["monthly"]["charge_total"], 1);
    let month_adm_plan = &after_month_view["monthly"]["kinds"][0];
    assert_eq!(month_adm_plan["charge"], 1);
    let month_balance = month_adm_plan["balance_before"].as_u64().unwrap();
    assert!(month_balance > 597, "{month_balance}");
    assert_eq!(month_adm_plan["balance_after"], month_balance - 1);
    assert!(month_adm_plan["stops"].as_array().unwrap().is_empty());
    let country_after_month = client.call("query_state", json!({"kind": "country", "args": {}}));
    assert_eq!(
        country_after_month["data"]["monarch_power"]["adm"],
        month_balance
    );
    for action in after_month_view["policies"].as_array().unwrap() {
        if action["active"] == true {
            assert_eq!(action["disable"]["block"], "locked");
        }
    }

    // 到期日当天可撤：取消费用不退款、修订与事件一致、重放给 stale_quote。
    let earliest = start.checked_add_months(12).unwrap();
    assert_eq!(earliest.to_string(), "1445.11.11");
    let to_earliest = days_until(next_month, earliest);
    let advanced_boundary = client.call("advance", json!({"days": to_earliest}));
    assert_eq!(advanced_boundary["ok"], true, "{advanced_boundary}");
    assert_eq!(advanced_boundary["data"]["clock"]["date"], "1445.11.11");
    assert!(
        !advanced_boundary["events_delta"]
            .as_array()
            .unwrap()
            .iter()
            .any(|event| event["kind"]["type"] == "policy_changed")
    );
    let boundary_legal = client.call("legal_actions", json!({"scope": "policies", "args": {}}));
    let cancel = legal_policy_action(&boundary_legal["data"], "first_monopoly_act", false);
    assert_eq!(cancel["available"], true);
    assert_eq!(cancel["error_code"], Value::Null);
    let cancel_expected: augustus_core::PolicyExpectation =
        serde_json::from_value(cancel["args"]["expected"].clone()).unwrap();
    assert_eq!(cancel_expected.previous_started_on, Some(start));
    assert_eq!(cancel_expected.earliest_revoke_on, Some(earliest));
    let before_cancel = client.call("query_state", json!({"kind": "country", "args": {}}));
    let adm_before_cancel = before_cancel["data"]["monarch_power"]["adm"]
        .as_u64()
        .unwrap();
    let cancel_args = cancel["args"].clone();
    let cancelled = client.call(
        "execute_command",
        json!({"kind": cancel["kind"], "args": cancel_args}),
    );
    assert_eq!(cancelled["ok"], true, "{cancelled}");
    let cancel_delta = cancelled["events_delta"].as_array().unwrap();
    assert_eq!(cancel_delta.len(), 1, "{cancelled}");
    assert_eq!(cancel_delta[0]["kind"]["type"], "policy_changed");
    assert_eq!(cancel_delta[0]["kind"]["policy_id"], "first_monopoly_act");
    assert_eq!(cancel_delta[0]["kind"]["active"], false);
    assert_eq!(cancel_delta[0]["kind"]["reason"], "manual");
    let after_cancel_country = client.call("query_state", json!({"kind": "country", "args": {}}));
    assert_eq!(
        after_cancel_country["data"]["monarch_power"]["adm"], adm_before_cancel,
        "cancelling a policy must not refund past fees"
    );
    let after_cancel = client.call("query_state", json!({"kind": "policies", "args": {}}));
    assert_eq!(after_cancel["data"]["revision"], 3);
    assert_eq!(after_cancel["data"]["capacity"]["total_used"], 1);
    let adm_capacity = &after_cancel["data"]["capacity"]["kinds"][0];
    assert_eq!(adm_capacity["used"], 1);
    assert_eq!(adm_capacity["free_used"], 1);
    assert_eq!(adm_capacity["paid_used"], 0);
    assert_eq!(adm_capacity["monthly_due"], 0);
    assert_eq!(after_cancel["data"]["monthly"]["charge_total"], 0);
    let replay_cancel = client.call(
        "execute_command",
        json!({"kind": "set_policy", "args": cancel_args}),
    );
    assert_eq!(replay_cancel["ok"], false, "{replay_cancel}");
    assert_eq!(replay_cancel["code"], "policy.stale_quote");

    // 重开后在下一月因余额不足自动停用：保留免费项并发 insufficient 事件。
    let reopen_legal = client.call("legal_actions", json!({"scope": "policies", "args": {}}));
    let reopen = legal_policy_action(&reopen_legal["data"], "first_monopoly_act", true);
    assert_eq!(reopen["available"], true);
    let reopen_expected: augustus_core::PolicyExpectation =
        serde_json::from_value(reopen["args"]["expected"].clone()).unwrap();
    assert_eq!(
        reopen_expected.earliest_revoke_on,
        earliest.checked_add_months(12)
    );
    let reopened = client.call(
        "execute_command",
        json!({"kind": reopen["kind"], "args": reopen["args"]}),
    );
    assert_eq!(reopened["ok"], true, "{reopened}");
    let reopen_country = client.call("query_state", json!({"kind": "country", "args": {}}));
    let adm_after_reopen = reopen_country["data"]["monarch_power"]["adm"]
        .as_u64()
        .unwrap();
    assert_eq!(adm_after_reopen, reopen_expected.balance_before as u64 - 1);
    let drained = client.call(
        "debug_exec",
        json!({
            "kind": "add_power",
            "args": {"kind": "adm", "amount": -(adm_after_reopen as i64)}
        }),
    );
    assert_eq!(drained["ok"], true, "{drained}");
    let zero_country = client.call("query_state", json!({"kind": "country", "args": {}}));
    assert_eq!(zero_country["data"]["monarch_power"]["adm"], 0);
    let shortfall = client.call("query_state", json!({"kind": "policies", "args": {}}));
    assert_eq!(shortfall["data"]["revision"], 4);
    let shortfall_plan = &shortfall["data"]["monthly"];
    assert_eq!(shortfall_plan["charge_total"], 0);
    assert_eq!(shortfall_plan["raw_monthly_total"], 1);
    let shortfall_stops = shortfall_plan["planned_stops"].as_array().unwrap();
    assert_eq!(shortfall_stops.len(), 1);
    assert_eq!(shortfall_stops[0]["policy_id"], "first_monopoly_act");
    assert_eq!(shortfall_stops[0]["reason"], "insufficient");
    let next_shortfall = next_month_start(earliest);
    let shortfall_days = days_until(earliest, next_shortfall);
    let stopped_advance = client.call("advance", json!({"days": shortfall_days}));
    assert_eq!(stopped_advance["ok"], true, "{stopped_advance}");
    assert_eq!(stopped_advance["data"]["clock"]["date"], "1445.12.1");
    let stopped_events: Vec<_> = stopped_advance["events_delta"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|event| event["kind"]["type"] == "policy_changed")
        .collect();
    assert_eq!(stopped_events.len(), 1, "{stopped_advance}");
    assert_eq!(stopped_events[0]["kind"]["country"], "FRA");
    assert_eq!(stopped_events[0]["kind"]["policy_id"], "first_monopoly_act");
    assert_eq!(stopped_events[0]["kind"]["active"], false);
    assert_eq!(stopped_events[0]["kind"]["reason"], "insufficient");
    let polled_stop = client.call(
        "poll_events",
        json!({
            "since_seq": 0,
            "since_ai_seq": 0,
            "country": "FRA",
            "types": ["policy_changed"]
        }),
    );
    let stop_events: Vec<_> = polled_stop["events_delta"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|event| {
            event["kind"]["policy_id"] == "first_monopoly_act"
                && event["kind"]["reason"] == "insufficient"
        })
        .collect();
    assert_eq!(stop_events.len(), 1, "{polled_stop}");
    assert_eq!(stop_events[0]["kind"]["active"], false);
    let stopped = client.call("query_state", json!({"kind": "policies", "args": {}}));
    assert_eq!(stopped["ok"], true, "{stopped}");
    let stopped_view = &stopped["data"];
    assert_eq!(stopped_view["revision"], 5);
    assert_eq!(stopped_view["capacity"]["total_used"], 1);
    assert_eq!(stopped_view["monthly"]["charge_total"], 0);
    assert!(
        stopped_view["monthly"]["planned_stops"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    let stopped_entry = stopped_view["policies"]
        .as_array()
        .unwrap()
        .iter()
        .find(|policy| policy["id"] == "first_monopoly_act")
        .unwrap();
    assert_eq!(stopped_entry["active"], false);
    assert!(stopped_entry["started_on"].is_null());
    assert!(stopped_entry["earliest_revoke_on"].is_null());

    // 存读档后查询与摘要保持一致。
    let stopped_country = client.call("query_state", json!({"kind": "country", "args": {}}));
    let saved = client.call("session_save", json!({"path": save_path}));
    assert_eq!(saved["ok"], true, "{saved}");
    let loaded = client.call("session_load", json!({"path": save_path}));
    assert_eq!(loaded["ok"], true, "{loaded}");
    let reloaded = client.call("query_state", json!({"kind": "policies", "args": {}}));
    assert_eq!(reloaded["ok"], true, "{reloaded}");
    assert_eq!(reloaded["data"], stopped["data"]);
    let reloaded_country = client.call("query_state", json!({"kind": "country", "args": {}}));
    assert_eq!(
        reloaded_country["data"]["policies"],
        stopped_country["data"]["policies"]
    );
    assert_eq!(
        reloaded_country["data"]["monarch_power"],
        stopped_country["data"]["monarch_power"]
    );
}

#[test]
fn administration_mcp_quotes_are_seat_scoped_and_single_use() {
    let directory = tempdir().unwrap();
    let root = directory.path();
    fs::create_dir_all(root.join("mod/map")).unwrap();
    fs::write(
        root.join("mod/map/area.txt"),
        "capital_area = { 2 } coast_area = { 1 3 } foreign_area = { 4 5 6 }",
    )
    .unwrap();
    let manifest = root.join("overlays.json");
    fs::write(
        &manifest,
        json!([{"id":"mod:administration","kind":"mod","root":"mod","replace_paths":[]}])
            .to_string(),
    )
    .unwrap();
    let mut client = McpClient::spawn();
    initialize_mcp_client(&mut client, "administration");
    assert_eq!(
        client.request("tools/list", json!({}))["tools"]
            .as_array()
            .unwrap()
            .len(),
        13
    );
    let start = client.call(
        "session_start",
        json!({"mode":"headless","game_dir":ROOT,"country":"FRA","overlays":manifest}),
    );
    assert_eq!(start["ok"], true, "{start}");
    for kind in ["administration", "core_grades", "trade_companies"] {
        let read = client.call("query_state", json!({"kind":kind,"args":{"province_id":2}}));
        assert_eq!(read["ok"], true, "{read}");
        for args in [
            json!({"province_id":4}),
            json!({"tag":"ENG"}),
            json!({"province_id":99999}),
        ] {
            let denied = client.call("query_state", json!({"kind":kind,"args":args}));
            assert_eq!(denied["ok"], false, "{denied}");
        }
    }
    let read = client.call(
        "legal_actions",
        json!({"scope":"administration","args":{"area":"coast_area"}}),
    );
    assert_eq!(read["ok"], true, "{read}");
    let row = &read["data"]["actions"][0];
    assert_eq!(row["kind"], "set_area_status", "{read}");
    assert_eq!(row["available"], true, "{read}");
    let command = json!({"kind":row["kind"],"args":row["args"]});
    let mut forged = command.clone();
    forged["args"]["country"] = json!("ENG");
    assert_eq!(client.call("execute_command", forged)["ok"], false);
    let receipt = client.call("execute_command", command.clone());
    assert_eq!(receipt["ok"], true, "{receipt}");
    assert_eq!(client.call("execute_command", command)["ok"], false);
}

#[test]
fn f28_france_guard_mcp_shares_thirteen_tools_and_rejects_unauthorized_actions() {
    let mut client = McpClient::spawn();
    initialize_mcp_client(&mut client, "m6f");
    let tools = client.request("tools/list", json!({}));
    assert_eq!(tools["tools"].as_array().unwrap().len(), 13);
    let start = client.call(
        "session_start",
        json!({"mode":"headless","game_dir":ROOT,"country":"FRA"}),
    );
    assert_eq!(start["ok"], true, "{start}");
    for kind in ["revolution", "revolutionary_guard", "french_revolution"] {
        let read = client.call("query_state", json!({"kind":kind,"args":{}}));
        assert_eq!(read["ok"], true, "{read}");
        let rows = client.call("legal_actions", json!({"scope":kind,"args":{}}));
        assert_eq!(rows["ok"], true, "{rows}");
        if kind == "revolution" {
            let list = rows["data"]["actions"].as_array().unwrap();
            assert_eq!(list.len(), 2);
            assert!(list.iter().all(|row| row["available"] == false));
        }
    }
    let rejected=client.call("execute_command",json!({"kind":"set_army_drill","args":{"army_id":999999,"enabled":true,"expected":{"started_on":null}}}));
    assert_eq!(rejected["ok"], false, "{rejected}");
}

#[test]
fn m7c_mcp_court_succession_and_faith_share_thirteen_tools() {
    let mut client = McpClient::spawn();
    initialize_mcp_client(&mut client, "m7c");
    assert_eq!(
        client.request("tools/list", json!({}))["tools"]
            .as_array()
            .unwrap()
            .len(),
        13
    );
    let start = client.call(
        "session_start",
        json!({"mode":"headless","game_dir":ROOT,"country":"FRA"}),
    );
    assert_eq!(start["ok"], true, "{start}");
    for (kind, key) in [
        ("court", "ruler"),
        ("succession", "outcome"),
        ("faith_resources", "country"),
        ("war_taxes", "monthly_mil"),
    ] {
        let reply = client.call("query_state", json!({"kind":kind,"args":{}}));
        assert_eq!(reply["ok"], true, "{reply}");
        assert!(reply["data"].get(key).is_some(), "{reply}");
    }
    let rows = client.call("legal_actions", json!({"scope":"diplomacy:ENG","args":{}}));
    let actions = rows["data"]["actions"].as_array().unwrap();
    for kind in [
        "royal_marriage",
        "break_marriage",
        "claim_throne",
        "accept_succession",
        "decline_succession",
    ] {
        assert!(actions.iter().any(|a| a["kind"] == kind), "{rows}");
        let reply = client.call(
            "execute_command",
            json!({"kind":kind,"args":{"target":"XXX"}}),
        );
        assert_eq!(reply["ok"], false, "{reply}");
    }
    let reply = client.call(
        "execute_command",
        json!({"kind":"change_church_aspect","args":{"action":{"Unlock":"x"},"revision":0}}),
    );
    assert_eq!(reply["ok"], false, "{reply}");
}

#[path = "mini_eu4_simulation/capacity.rs"]
mod capacity;
