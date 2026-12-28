// SPDX-License-Identifier: GPL-3.0-only
use augustus_core::{
    CelestialBlock as Block, Command, CommandError, LedgerPolicy, ModifierKey, ModifierSource,
    ModifierValue, Money, SAVE_SCHEMA_VERSION, SaveCodec, SaveEnvelope, SavedGame, Simulation,
    World,
    debug::{DebugCommand, DebugContext, execute_debug},
    query::{QueryRequest, QueryResponse},
    sync::SeatSyncTarget,
};
use augustus_eu4::{
    content::{ContentLayer, ContentStack, LayerKind, MountSource},
    world::OpeningWorld,
};
use std::fs;

const PORT: &str = "open_port";
const ORDER: &str = "fund_new_centers_of_education_decree";

fn opening(mandate: &str, cost: &str, enabled: bool, ruler: bool) -> OpeningWorld {
    opening_with(mandate, cost, enabled, ruler, &[])
}

fn opening_with(
    mandate: &str,
    cost: &str,
    enabled: bool,
    ruler: bool,
    files: &[(&str, &str)],
) -> OpeningWorld {
    let base = ContentStack::single_base(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/mini_eu4"
    ));
    let overlay = tempfile::tempdir().unwrap();
    let write = |file: &str, body: &str| {
        let path = overlay.path().join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, body).unwrap();
    };
    write(
        "common/defines/port.lua",
        &format!(
            r#"
        NDefines.NDiplomacy.CELESTIAL_EMPIRE_DEFAULT_INFLUENCE = {mandate}
        NDefines.NDiplomacy.CELESTIAL_EMPIRE_MODIFIER_THRESHOLD = 50
        NDefines.NDiplomacy.CELESTIAL_EMPIRE_REFORM_MIN_VALUE = 80
        NDefines.NDiplomacy.CELESTIAL_EMPIRE_REFORM_COST = {cost}
        NDefines.NDiplomacy.CELESTIAL_EMPIRE_REFORM_STABILITY_COST = 1
    "#
        ),
    );
    write(
        "common/governments/court.txt",
        "monarchy = { basic_reform = crown }",
    );
    write(
        "common/government_reforms/court.txt",
        "crown = { basic_reform = yes monarchy = yes has_meritocracy = yes }",
    );
    let monarch = if ruler {
        "1444.1.1 = { monarch = { name = River adm = 2 dip = 3 mil = 1 birth_date = 1410.1.1 } }"
    } else {
        ""
    };
    write(
        "history/countries/FRA - Fen.txt",
        &format!("capital = 2 technology_group = belt government = monarchy {monarch}"),
    );
    write(
        "history/diplomacy/celestial_empire.txt",
        "1444.1.1 = { celestial_emperor = FRA }",
    );
    write(
        "common/tradenodes/port.txt",
        "bay = { members = { 1 2 3 } }",
    );
    write("common/prices/reed.txt", "reed = { base_price = 4 }");
    write(
        "common/static_modifiers/zz_port.txt",
        r#"
        base_values = { diplomats = 1 }
        positive_mandate = { global_unrest = -2 }
        negative_mandate = { global_unrest = 5 meritocracy = -2 }
    "#,
    );
    write(
        "common/decrees/port.txt",
        &format!("{ORDER} = {{ duration = 9 cost = 3 modifier = {{ technology_cost = -0.1 }} }}"),
    );
    write(
        "common/imperial_reforms/port.txt",
        r#"
        closed = { empire = celestial_empire disabled_by = open_port emperor = { diplomats = 2 } }
        open_port = { empire = celestial_empire emperor = { diplomats = 1 trade_efficiency = 0.05 } }
        dock = { empire = celestial_empire trigger = { empire_of_china_reform_passed = open_port empire_of_china_num_reforms_passed = 1 } emperor = { trade_efficiency = 0.1 } }
        fleet = { empire = celestial_empire trigger = { empire_of_china_reform_passed = dock empire_of_china_reform_passed = open_port } emperor = { diplomats = 1 } }
        unknown = { empire = celestial_empire trigger = { mystery = yes } emperor = { diplomats = 1 } }
        incomplete = { empire = celestial_empire emperor = { diplomats = 1 discipline = 0.1 } }
        shared = { empire = celestial_empire emperor = { diplomats = 1 } member = { diplomats = 1 } }
        west = { empire = hre emperor = { diplomats = 1 } }
    "#,
    );
    write(
        "common/on_actions/port.txt",
        "on_mandate_reform_passed = { if = { limit = { has_country_flag = reward } add_prestige = 3 } }",
    );
    let lower = tempfile::tempdir().unwrap();
    fs::create_dir_all(lower.path().join("common/imperial_reforms")).unwrap();
    fs::write(
        lower.path().join("common/imperial_reforms/removed.txt"),
        "removed = { empire = celestial_empire emperor = { diplomats = 1 } }",
    )
    .unwrap();
    write("common/imperial_reforms/removed.txt", "");
    for (path, body) in files {
        write(path, body);
    }
    let mut layers = base.layers().to_vec();
    layers.push(ContentLayer {
        id: "Mandate of Heaven".into(),
        kind: if enabled {
            LayerKind::Dlc
        } else {
            LayerKind::Mod
        },
        source: MountSource::Directory(lower.path().into()),
        replace_paths: vec![],
    });
    layers.push(ContentLayer {
        id: "mod:ports".into(),
        kind: LayerKind::Mod,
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

fn debug(world: &mut World, sim: &mut Simulation, command: DebugCommand) {
    let mut player = Some("FRA".into());
    let mut tainted = false;
    let mut ctx = DebugContext::when_enabled(true, world, sim, &mut player, &mut tainted).unwrap();
    execute_debug(&mut ctx, command).unwrap();
}

#[test]
fn reform_charges_both_resources_only_on_a_current_affordable_quote() {
    for (mandate, cost, expected) in [
        ("79.999", "70", Err(Block::BelowReformMinimum)),
        ("80", "81", Err(Block::InsufficientMandate)),
        ("80", "70", Ok(Money::from(10))),
        ("80.001", "70", Ok(Money::new(10001, 3))),
    ] {
        let first = opening(mandate, cost, true, true);
        let date = first.start_date();
        let mut w = first.state().clone();
        let mut sim = Simulation::new(date);
        let quote = |w: &World| w.quote_celestial_reform("FRA", PORT, date);
        assert_eq!(quote(&w).map(|q| q.mandate_after), expected);
        let Ok(after) = expected else { continue };
        let old = Command::EnactCelestialReform {
            country: "FRA".into(),
            expected: quote(&w).unwrap(),
        };
        for value in [-3, -2] {
            debug(
                &mut w,
                &mut sim,
                DebugCommand::SetStability {
                    country: None,
                    value,
                },
            );
            let err = if value == -3 {
                Block::InsufficientStability
            } else {
                Block::StaleQuote
            };
            assert!(
                matches!(w.execute(old.clone(),date),Err(CommandError::Celestial(b)) if b==err)
            );
            assert_eq!(w.mandate(), first.state().mandate());
            assert_eq!(w.country("FRA").unwrap().stability, value);
            assert_eq!(
                w.diplomat_capacity("FRA"),
                first.state().diplomat_capacity("FRA")
            );
            assert!(w.celestial().passed_reforms.is_empty());
        }
        let q = quote(&w).unwrap();
        assert_eq!(
            (q.cost, q.min_mandate, q.stability_cost, q.stability_after),
            (70.into(), 80.into(), 1, -3)
        );
        let command = Command::EnactCelestialReform {
            country: "FRA".into(),
            expected: q,
        };
        w.execute(command.clone(), date).unwrap();
        assert!(matches!(
            w.execute(command, date),
            Err(CommandError::Celestial(Block::AlreadyPassed))
        ));
        assert_eq!(w.mandate(), Some(after));
        assert_eq!(w.country("FRA").unwrap().stability, -3);
    }
}

#[test]
fn reform_requires_control_and_checks_each_declared_condition_before_payment() {
    let first = opening("100", "5", true, true);
    let date = first.start_date();
    let mut w = first.state().clone();
    let quote = |w: &World, id: &str| w.quote_celestial_reform("FRA", id, date);
    assert_eq!(
        quote(opening("100", "5", false, true).state(), PORT),
        Err(Block::NotEmperor)
    );
    assert_eq!(
        quote(opening("100", "5", true, false).state(), PORT),
        Err(Block::NoMonarch)
    );
    assert_eq!(
        w.quote_celestial_reform("ENG", PORT, date),
        Err(Block::NotEmperor)
    );
    let read = |seat| {
        let QueryResponse::Celestial(view) = w.execute_query(
            &seat,
            &[1; 8],
            LedgerPolicy::Standard,
            date,
            &QueryRequest::Celestial,
        ) else {
            panic!()
        };
        view.private
    };
    assert!(
        read(SeatSyncTarget::Observer {
            focus: Some("FRA".into())
        })
        .is_none()
    );
    let expected = read(SeatSyncTarget::Country("FRA".into())).unwrap().reforms[PORT]
        .clone()
        .unwrap();
    assert_eq!(quote(&w, "dock"), Err(Block::ReformConditions));
    for id in ["unknown", "incomplete", "shared", "west", "removed"] {
        assert_eq!(quote(&w, id), Err(Block::UnsupportedReform));
    }
    let mut flagged = w
        .clone()
        .with_initial_country_flags([("FRA".into(), ["reward".into()].into())].into());
    let command = Command::EnactCelestialReform {
        country: "FRA".into(),
        expected,
    };
    use augustus_core::lockstep::{FrameError, Host, Proposal, Seat};
    let seats = [
        (
            1,
            Seat {
                country: "FRA".into(),
                peer: Some(1),
            },
        ),
        (
            2,
            Seat {
                country: "ENG".into(),
                peer: Some(2),
            },
        ),
    ]
    .into();
    let mut host = Host::new(&mut w, 1, seats, false, 1).unwrap();
    let proposal = |seat| Proposal {
        generation: 1,
        seat,
        sequence: 1,
        command: command.clone(),
    };
    assert!(matches!(
        host.submit(2, proposal(1)),
        Err(FrameError::Peer(1))
    ));
    assert!(matches!(
        host.submit(2, proposal(2)),
        Err(FrameError::Actor(2))
    ));
    assert!(host.submit(1, proposal(1)).is_ok());
    assert!(matches!(
        flagged.execute(command.clone(), date),
        Err(CommandError::Celestial(Block::UnsupportedReformHook))
    ));
    assert_eq!(flagged.celestial(), w.celestial());
    assert_eq!(flagged.country("FRA").unwrap().stability, 0);
    let conflict = Command::EnactCelestialReform {
        country: "FRA".into(),
        expected: quote(&w, "closed").unwrap(),
    };
    w.execute(command, date).unwrap();
    assert!(matches!(
        w.execute(conflict, date),
        Err(CommandError::Celestial(Block::ReformConflict))
    ));
    assert_eq!(quote(&w, "fleet"), Err(Block::ReformConditions));
    assert_eq!(w.mandate(), Some(95.into()));
    assert_eq!(w.country("FRA").unwrap().stability, -1);
    w.execute(
        Command::EnactCelestialReform {
            country: "FRA".into(),
            expected: quote(&w, "dock").unwrap(),
        },
        date,
    )
    .unwrap();
    assert!(quote(&w, "fleet").is_ok());
}

#[test]
fn emperor_benefits_survive_reload_with_busy_diplomats_and_end_on_extinction() {
    let first = opening("81", "71", true, true);
    let date = first.start_date();
    let mut w = first.state().clone();
    let mut sim = Simulation::new(date);
    let unrest = |w: &World| {
        w.country_modifier_breakdown("FRA", ModifierKey::GlobalUnrest)
            .unwrap()
            .entries
            .into_iter()
            .find_map(|entry| match (entry.source, entry.value) {
                (ModifierSource::Celestial { id }, ModifierValue::Flat(n))
                    if id == "positive_mandate" || id == "negative_mandate" =>
                {
                    Some(n)
                }
                _ => None,
            })
            .unwrap()
    };
    let income = |w: &World| w.country_monthly_budget("FRA").unwrap().trade;
    let rate = |w: &World| {
        w.country_modifier_breakdown("FRA", ModifierKey::TradeEfficiency)
            .unwrap()
            .permille_total
    };
    let before = income(&w);
    assert!(before > Money::ZERO);
    let base = w.diplomat_capacity("FRA");
    let other = w.diplomat_capacity("ENG");
    let old_rate = rate(&w);
    assert!(unrest(&w) < Money::ZERO);
    let decree = w.quote_celestial_decree("FRA", ORDER, date).unwrap();
    w.execute(
        Command::EnactCelestialDecree {
            country: "FRA".into(),
            expected: decree,
        },
        date,
    )
    .unwrap();
    let active = w.active_celestial_decree().cloned();
    w.execute(
        Command::SendImproveRelations {
            actor: "FRA".into(),
            target: "ENG".into(),
        },
        date,
    )
    .unwrap();
    let busy = w.diplomacy().diplomat_pool("FRA");
    assert!((4..=6).any(|p| matches!(
        w.quote_claim("FRA", "ENG", p, date),
        Err(augustus_core::DiplomacyError::NoDiplomat)
    )));
    let q = w.quote_celestial_reform("FRA", PORT, date).unwrap();
    w.execute(
        Command::EnactCelestialReform {
            country: "FRA".into(),
            expected: q,
        },
        date,
    )
    .unwrap();
    assert_eq!(w.diplomat_capacity("FRA"), base + 1);
    assert_eq!(w.diplomat_capacity("ENG"), other);
    assert_eq!(w.diplomacy().diplomat_pool("FRA"), busy);
    assert_eq!(rate(&w), old_rate + 50);
    let after = income(&w);
    assert!(after > before);
    assert_eq!(w.mandate(), Some(10.into()));
    assert_eq!(unrest(&w), Money::from(4));
    assert!(w.next_meritocracy_month("FRA").unwrap().credited < Money::ZERO);
    assert_eq!(w.next_mandate_month().unwrap().opening, Money::from(10));
    assert_eq!(w.active_celestial_decree(), active.as_ref());
    let province = (4..=6)
        .find(|&p| w.quote_claim("FRA", "ENG", p, date).is_ok())
        .unwrap();
    // Only pre-v20 saves may introduce a timed claim. New claims require a paid covert order.
    assert!(
        w.execute(
            Command::FabricateClaim {
                country: "FRA".into(),
                target: "ENG".into(),
                province
            },
            date
        )
        .is_err()
    );
    let (slot, completes_on) = w.quote_claim("FRA", "ENG", province, date).unwrap();
    let mut save = serde_json::json!(SaveEnvelope {
        rules_selection: Default::default(),
        schema_version: 19,
        module_id: "eu4".into(),
        content_root: "mini".into(),
        debug_tainted: false,
        opening_date: date,
        game: SavedGame::capture(&w, &sim, "FRA"),
    });
    for section in ["diplomacy", "diplomacy_rules"] {
        save["game"][section]
            .as_object_mut()
            .unwrap()
            .remove("succession");
    }
    for key in [
        "lineage",
        "court",
        "church",
        "identity",
        "rivalry",
        "trade_centers",
        "great_powers",
        "revolution",
        "revolutionary_guard",
        "company_investments",
        "trading_policies",
        "trade_propagation",
        "defender_of_faith",
        "espionage",
    ] {
        save["game"].as_object_mut().unwrap().remove(key);
    }
    let task = augustus_core::DiplomatTask::FabricatingClaim {
        target_country: "ENG".into(),
        province,
        started_on: date,
        completes_on,
    };
    let tasks = save["game"]["diplomacy"]["diplomats"]["FRA"]["tasks"]
        .as_array_mut()
        .unwrap();
    tasks.resize(slot + 1, serde_json::json!("idle"));
    tasks[slot] = serde_json::json!(task);
    let restored = SaveCodec::decode_json(&serde_json::to_vec(&save).unwrap()).unwrap();
    w = restored.game.restore(first.state()).unwrap().world;
    let assigned = w.diplomacy().diplomat_pool("FRA");
    assert_ne!(assigned, busy);
    assert_eq!(assigned.tasks()[slot], task);
    assert!(w.capture_espionage().networks.is_empty());
    let current = SaveEnvelope {
        rules_selection: Default::default(),
        schema_version: SAVE_SCHEMA_VERSION,
        module_id: "eu4".into(),
        content_root: "mini".into(),
        debug_tainted: false,
        opening_date: date,
        game: SavedGame::capture(&w, &sim, "FRA"),
    };
    w = SaveCodec::decode_current_json(&SaveCodec::encode_json(&current).unwrap())
        .unwrap()
        .game
        .restore(first.state())
        .unwrap()
        .world;
    assert_eq!(w.diplomat_capacity("FRA"), base + 1);
    assert_eq!(w.diplomacy().diplomat_pool("FRA"), assigned);
    assert_eq!(income(&w), after);
    assert_eq!(w.active_celestial_decree(), active.as_ref());
    assert_eq!(
        w.quote_celestial_reform("FRA", PORT, date),
        Err(Block::AlreadyPassed)
    );
    let can_reassign = |mut world: World| {
        world
            .execute(
                Command::RecallDiplomat {
                    actor: "FRA".into(),
                    target: "ENG".into(),
                },
                date,
            )
            .unwrap();
        let future = date.checked_add_days(110).unwrap();
        world
            .quote_diplomatic_action(
                "FRA",
                "ENG",
                augustus_core::DiplomaticAction::SendImproveRelations,
                future,
            )
            .allowed
    };
    assert!(can_reassign(w.clone()));
    for province in 1..=3 {
        debug(
            &mut w,
            &mut sim,
            DebugCommand::OwnProvince {
                province,
                country: Some("ENG".into()),
                with_core: true,
            },
        );
    }
    assert!(w.celestial().passed_reforms.is_empty());
    assert_eq!(w.diplomat_capacity("FRA"), base);
    assert_eq!(rate(&w), old_rate);
    assert_eq!(w.diplomacy().diplomat_pool("FRA"), assigned);
    // 原先的外交官已返程时，额外槽中的在途任务仍占用一个名额。
    assert!(!can_reassign(w));
}

#[test]
fn reform_ai_resumes_after_human_control_and_preserves_the_running_decree_across_reload() {
    let first = opening_with(
        "100",
        "5",
        true,
        true,
        &[
            (
                "common/imperial_reforms/zz_choice.txt",
                r#"
            inactive = { empire = celestial_empire emperor = { diplomats = 2 } ai_will_do = { factor = 0 } }
            uncertain = { empire = celestial_empire emperor = { diplomats = 2 } ai_will_do = { factor = 99 modifier = { factor = 2 unknown_choice = yes } } }
            shipping = { empire = celestial_empire emperor = { trade_efficiency = 0.1 } ai_will_do = { factor = 1 modifier = { factor = 3 ai = yes } } }
            exchange = { empire = celestial_empire emperor = { diplomats = 1 } ai_will_do = { factor = 3 } }
        "#,
            ),
            (
                "common/decrees/port.txt",
                &format!(
                    "{ORDER} = {{ duration = 100 cost = 3 modifier = {{ technology_cost = -0.1 }} }}"
                ),
            ),
        ],
    );
    let mut w = first.state().clone();
    let date = first.start_date();
    let mut sim = Simulation::new(date);
    debug(
        &mut w,
        &mut sim,
        DebugCommand::SetStability {
            country: None,
            value: 2,
        },
    );
    let expected = w.quote_celestial_decree("FRA", ORDER, date).unwrap();
    w.execute(
        Command::EnactCelestialDecree {
            country: "FRA".into(),
            expected,
        },
        date,
    )
    .unwrap();
    let decree = w.active_celestial_decree().unwrap().clone();
    sim.advance_days(&mut w, 20, Some("FRA"));
    assert!(w.celestial().passed_reforms.is_empty());
    let mut loaded = SavedGame::capture(&w, &sim, "FRA")
        .restore(first.state())
        .unwrap();
    for (world, clock) in [
        (&mut w, &mut sim),
        (&mut loaded.world, &mut loaded.simulation),
    ] {
        clock.advance_days(world, 31, Some("ENG"));
        assert_eq!(world.celestial().passed_reforms, ["shipping".into()].into());
        assert_eq!(world.mandate(), Some(95.into()));
        assert_eq!(world.country("FRA").unwrap().stability, 1);
        assert_eq!(world.active_celestial_decree(), Some(&decree));
        clock.advance_days(world, 31, Some("FRA"));
        assert_eq!(world.mandate(), Some(95.into()));
        assert_eq!(world.active_celestial_decree(), Some(&decree));
        clock.advance_days(world, 28, Some("ENG"));
        assert_eq!(
            world.celestial().passed_reforms,
            ["shipping".into(), "exchange".into()].into()
        );
        assert_eq!(world.mandate(), Some(90.into()));
        assert!(world.active_celestial_decree().is_none());
    }
    assert_eq!(w.celestial(), loaded.world.celestial());
}

#[test]
fn reform_ai_waits_for_recovery_and_leaves_unsafe_but_legal_choices_to_players() {
    let files = [
        (
            "common/defines/recovery.lua",
            "NDefines.NDiplomacy.CELESTIAL_EMPIRE_MANDATE_PER_STABILITY = 1.2",
        ),
        (
            "common/disasters/court.txt",
            r#"court_crisis = {
            potential = { has_country_flag = crisis } can_start = { always = yes }
            can_stop = { always = no } can_end = { always = no }
            progress = { modifier = { factor = 50 } }
        }"#,
        ),
    ];
    let first = opening_with("100", "70", true, true, &files);
    let low = opening_with("80", "70", true, true, &files);
    let date = first.start_date();
    let cases = [
        (first.state(), 2, None, true),
        (low.state(), 2, None, false),
        (first.state(), 1, None, false),
        (first.state(), -1, None, false),
        (
            first.state(),
            2,
            Some(DebugCommand::CountryFlag {
                country: None,
                flag: "crisis".into(),
                set: true,
            }),
            false,
        ),
        (
            first.state(),
            2,
            Some(DebugCommand::ForceWar {
                attacker: "FRA".into(),
                defender: "ENG".into(),
            }),
            false,
        ),
    ];
    for (start, stability, extra, should_pass) in cases {
        let mut w = start.clone();
        let mut sim = Simulation::new(date);
        sim.advance_days(&mut w, 19, None);
        debug(
            &mut w,
            &mut sim,
            DebugCommand::SetStability {
                country: None,
                value: stability,
            },
        );
        let crisis = matches!(extra, Some(DebugCommand::CountryFlag { .. }));
        if let Some(action) = extra {
            debug(&mut w, &mut sim, action);
        }
        assert!(
            w.quote_celestial_reform("FRA", PORT, sim.clock().date())
                .is_ok()
        );
        let opening = w.next_mandate_month().unwrap().closing;
        sim.advance_days(&mut w, 1, Some("ENG"));
        if crisis {
            assert!(w.disasters().progress["FRA"].contains_key("court_crisis"));
        }
        if should_pass {
            assert_eq!(w.celestial().passed_reforms, [PORT.into()].into());
            assert_eq!(w.mandate(), Some(30.into()));
            assert_eq!(w.country("FRA").unwrap().stability, 1);
        } else {
            assert!(w.celestial().passed_reforms.is_empty());
            assert_eq!(w.mandate(), Some(opening));
            assert!(w.country("FRA").unwrap().stability >= stability);
        }
    }
    let mut w = first.state().clone();
    let mut sim = Simulation::new(date);
    debug(
        &mut w,
        &mut sim,
        DebugCommand::SetStability {
            country: None,
            value: 2,
        },
    );
    debug(
        &mut w,
        &mut sim,
        DebugCommand::CountryFlag {
            country: None,
            flag: "reward".into(),
            set: true,
        },
    );
    sim.advance_days(&mut w, 20, Some("ENG"));
    assert!(w.celestial().passed_reforms.is_empty());
    assert_eq!(w.mandate(), Some(100.into()));
    assert_eq!(w.country("FRA").unwrap().stability, 2);
    debug(
        &mut w,
        &mut sim,
        DebugCommand::CountryFlag {
            country: None,
            flag: "reward".into(),
            set: false,
        },
    );
    for province in 1..=3 {
        debug(
            &mut w,
            &mut sim,
            DebugCommand::OwnProvince {
                province,
                country: Some("ENG".into()),
                with_core: true,
            },
        );
    }
    sim.advance_days(&mut w, 31, Some("ENG"));
    assert!(w.celestial_emperor().is_none());
    assert!(w.celestial().passed_reforms.is_empty());
}

#[test]
fn emperor_reforms_follow_control_without_exposing_private_accounts() {
    use augustus_core::sync::SeatFrame;
    let first = opening("95", "10", true, true);
    let date = first.start_date();
    let mut w = first.state().clone();
    w.execute(
        Command::EnactCelestialDecree {
            country: "FRA".into(),
            expected: w.quote_celestial_decree("FRA", ORDER, date).unwrap(),
        },
        date,
    )
    .unwrap();
    w.execute(
        Command::EnactCelestialReform {
            country: "FRA".into(),
            expected: w.quote_celestial_reform("FRA", PORT, date).unwrap(),
        },
        date,
    )
    .unwrap();
    assert!(w.active_celestial_decree().is_some());
    assert!(w.corruption("FRA").is_some());
    assert!(w.province_devastation(1).is_some());
    let mut client = first.state().clone();
    let frame = |controlled| SeatFrame {
        date,
        humans: if controlled { &["FRA"] } else { &[] },
        events: &[],
    };
    let (initial, mut cursor) = w.extract_seat_baseline(
        SeatSyncTarget::Country("FRA".into()),
        &[0, 2, 2, 2, 2, 2, 2],
        frame(true),
    );
    client
        .apply_authoritative_baseline(first.state(), &initial)
        .unwrap();
    assert!(client.celestial().passed_reforms.contains(PORT));
    assert!(w.quote_celestial_reform("FRA", "dock", date).is_ok());
    assert!(client.quote_celestial_reform("FRA", "dock", date).is_err());
    for controlled in [false, true] {
        let patch = w.extract_seat_delta(&mut cursor, frame(controlled), &Default::default(), None);
        client
            .apply_authoritative_patch(first.state(), &patch)
            .unwrap();
        assert_eq!(client.celestial().passed_reforms.contains(PORT), controlled);
        assert_eq!(
            client.active_celestial_decree(),
            w.active_celestial_decree()
        );
    }
    let (watch, _) = w.extract_seat_baseline(
        SeatSyncTarget::Observer {
            focus: Some("FRA".into()),
        },
        &[0, 2, 2, 2, 2, 2, 2],
        frame(true),
    );
    client
        .apply_authoritative_baseline(first.state(), &watch)
        .unwrap();
    assert!(client.celestial().passed_reforms.is_empty());
    assert!(client.corruption("FRA").is_none());
    assert!(client.province_devastation(1).is_none());
}

fn succession_opening() -> OpeningWorld {
    opening_with(
        "90",
        "6",
        true,
        true,
        &[
            (
                "common/static_modifiers/zz_port.txt",
                "base_values = { diplomats = 2 } positive_mandate = { global_unrest = -2 } negative_mandate = { global_unrest = 5 meritocracy = -2 }",
            ),
            (
                "common/defines/contest.lua",
                r#"
            NDefines.NDiplomacy.PEACE_COST_TAKE_MANDATE = 12
            NDefines.NDiplomacy.PO_TAKE_MANDATE_PRESTIGE = 4
            NDefines.NDiplomacy.PO_TAKE_MANDATE_AE = 0
        "#,
            ),
            (
                "common/country_tags/mini.txt",
                r#"
            FRA = "countries/Fen.txt"
            ENG = "countries/Ember.txt"
            DEN = "countries/Shoal.txt"
            SWE = "countries/Hill.txt"
        "#,
            ),
            ("common/countries/Shoal.txt", "color = { 88 111 44 }"),
            ("common/countries/Hill.txt", "color = { 120 42 178 }"),
            (
                "history/countries/DEN - Shoal.txt",
                "capital = 4 technology_group = belt government = monarchy",
            ),
            (
                "history/countries/SWE - Hill.txt",
                "capital = 6 technology_group = belt government = monarchy",
            ),
            (
                "history/countries/ENG - Ember.txt",
                "capital = 5 technology_group = belt government = monarchy",
            ),
            (
                "history/provinces/1 - Dawn.txt",
                "owner = FRA controller = SWE add_core = FRA base_tax = 7 base_production = 8 base_manpower = 5 trade_goods = reed",
            ),
            (
                "history/provinces/2 - Lark.txt",
                "owner = FRA controller = ENG add_core = FRA base_tax = 6 base_production = 9 base_manpower = 5 trade_goods = reed",
            ),
            (
                "history/provinces/4 - Rose.txt",
                "owner = DEN controller = DEN add_core = DEN base_tax = 4 base_production = 9 base_manpower = 5 trade_goods = reed",
            ),
            (
                "history/provinces/5 - Ash.txt",
                "owner = ENG controller = DEN add_core = ENG base_tax = 3 base_production = 9 base_manpower = 5 trade_goods = reed",
            ),
            (
                "history/provinces/6 - Moss.txt",
                "owner = SWE controller = SWE add_core = SWE base_tax = 8 base_production = 2 base_manpower = 5 trade_goods = reed",
            ),
            (
                "common/cb_types/crown.txt",
                r#"cb_take_mandate = {
            valid_for_subject = no war_goal = crown_battle
            prerequisites_self = { is_subject = no }
            prerequisites = { FROM = { is_emperor_of_china = yes } NOT = { truce_with = FROM } }
        }"#,
            ),
            (
                "common/wargoal_types/crown.txt",
                r#"crown_battle = {
            type = take_capital attacker = {
                peace_options = { po_take_mandate }
                prestige_factor = 1 badboy_factor = 1 peace_cost_factor = 1
            }
        }"#,
            ),
            // 恢复与初始任期相同的余额和稳定度，隔离任期这一项差异。
            (
                "common/on_actions/crown.txt",
                r#"
            on_mandate_of_heaven_lost = { add_stability = 0 }
            on_mandate_of_heaven_gained = { add_stability = 1 set_mandate = 90 set_meritocracy = 100 }
        "#,
            ),
        ],
    )
}

#[test]
fn restored_emperor_rejects_previous_reform_decree_and_rival_war_on_the_same_day() {
    use augustus_core::{CasusBelli, OpeningWarSpec, PeaceTerms};
    let base = succession_opening();
    let date = base.start_date();
    // 仅用场景装配接口提供有战分的战争，实际换任都必须由双方主战国的和约命令成交。
    let conflict = |reign, attackers: &[&str], defender: &str| OpeningWarSpec {
        started_on: date,
        casus_belli: CasusBelli::TakeMandate { reign },
        attackers: attackers.iter().map(|t| (t.to_string(), date)).collect(),
        defenders: vec![(defender.into(), date)],
    };
    let initial_reign = base.state().celestial().reign;
    let mut w = base.state().clone().with_opening_wars(
        vec![
            conflict(initial_reign, &["SWE"], "FRA"),
            conflict(initial_reign, &["ENG"], "FRA"),
        ],
        vec![],
    );
    let claim = |war_id, proposer: &str, target: &str| Command::DemandMandate {
        war_id,
        proposer: proposer.into(),
        target: target.into(),
    };
    let claim_terms = PeaceTerms {
        take_mandate: true,
        ..Default::default()
    };
    let earlier = w.war_between("SWE", "FRA").unwrap().id();
    let first = w.war_between("ENG", "FRA").unwrap().id();
    assert!(
        w.quote_peace_order_in_war(earlier, "SWE", "FRA", claim_terms, date)
            .unwrap()
            .accepted
    );
    let old_reform = w.quote_celestial_reform("FRA", PORT, date).unwrap();
    let old_decree = w.quote_celestial_decree("FRA", ORDER, date).unwrap();
    let reform = |expected| Command::EnactCelestialReform {
        country: "FRA".into(),
        expected,
    };
    let decree = |expected| Command::EnactCelestialDecree {
        country: "FRA".into(),
        expected,
    };
    let rate = |w: &World, tag: &str, key| {
        w.country_modifier_breakdown(tag, key)
            .unwrap()
            .permille_total
    };
    let benefits = |w: &World, tag: &str| {
        (
            w.diplomat_capacity(tag),
            rate(w, tag, ModifierKey::TradeEfficiency),
            rate(w, tag, ModifierKey::TechnologyCost),
        )
    };
    let a = benefits(&w, "FRA");
    let b = benefits(&w, "ENG");
    w.execute(decree(old_decree.clone()), date).unwrap();
    w.execute(reform(old_reform.clone()), date).unwrap();
    assert_eq!(benefits(&w, "FRA"), (a.0 + 1, a.1 + 50, a.2 - 100));
    assert!(w.active_celestial_decree().is_some());
    assert!(w.celestial().passed_reforms.contains(PORT));
    w.execute(
        Command::SendImproveRelations {
            actor: "FRA".into(),
            target: "DEN".into(),
        },
        date,
    )
    .unwrap();
    let assigned = w.diplomacy().diplomat_pool("FRA");
    assert!(w.execute(claim(first, "FRA", "ENG"), date).is_err());
    assert!(w.execute(claim(first, "SWE", "FRA"), date).is_err());
    w.execute(claim(first, "ENG", "FRA"), date).unwrap();
    assert_eq!(w.celestial_emperor(), Some("ENG"));
    assert_eq!(benefits(&w, "ENG"), b);
    assert_eq!(benefits(&w, "FRA"), a);
    assert_eq!(w.diplomacy().diplomat_pool("FRA"), assigned);
    assert!(w.celestial().passed_reforms.is_empty());
    assert!(w.active_celestial_decree().is_none());
    assert!(w.execute(claim(earlier, "SWE", "FRA"), date).is_err());
    assert!(w.truce_between("ENG", "FRA").unwrap().active_on(date));
    assert!(
        !w.available_casus_belli("FRA", "ENG")
            .iter()
            .any(|c| matches!(c, CasusBelli::TakeMandate { .. }))
    );
    // 合成返位战争，单独考察同日任期。常规宣战因停战被禁止。
    let current_reign = w.celestial().reign;
    w = w.with_opening_wars(
        vec![conflict(current_reign, &["FRA", "DEN"], "ENG")],
        vec![],
    );
    let second = w.war_between("FRA", "ENG").unwrap().id();
    assert!(w.execute(claim(second, "DEN", "ENG"), date).is_err());
    w.execute(claim(second, "FRA", "ENG"), date).unwrap();
    assert_eq!(w.celestial_emperor(), Some("FRA"));
    let fresh_reform = w.quote_celestial_reform("FRA", PORT, date).unwrap();
    let fresh_decree = w.quote_celestial_decree("FRA", ORDER, date).unwrap();
    assert_ne!(old_reform.reign, fresh_reform.reign);
    assert_ne!(old_decree.reign, fresh_decree.reign);
    let mut comparable = old_reform.clone();
    comparable.reign = fresh_reform.reign;
    assert_eq!(comparable, fresh_reform);
    let mut comparable = old_decree.clone();
    comparable.reign = fresh_decree.reign;
    assert_eq!(comparable, fresh_decree);
    let before = w.celestial().clone();
    let stability = w.country("FRA").unwrap().stability;
    for order in [reform(old_reform), decree(old_decree)] {
        assert!(matches!(
            w.execute(order, date),
            Err(CommandError::Celestial(Block::StaleQuote))
        ));
        assert_eq!(w.celestial(), &before);
        assert_eq!(w.country("FRA").unwrap().stability, stability);
    }
    assert!(w.war_score("SWE", earlier).unwrap().total_milli >= 12_000);
    assert!(
        w.quote_peace_order_in_war(earlier, "SWE", "FRA", claim_terms, date)
            .is_err()
    );
    assert!(w.execute(claim(earlier, "SWE", "FRA"), date).is_err());
    assert_eq!(w.celestial(), &before);
    w.execute(
        Command::MakePeace {
            proposer: "SWE".into(),
            target: "FRA".into(),
            provinces: vec![],
        },
        date,
    )
    .unwrap();
    assert!(w.war(earlier).is_none());
    assert_eq!(w.celestial_emperor(), Some("FRA"));
    w.execute(decree(fresh_decree), date).unwrap();
    w.execute(reform(fresh_reform), date).unwrap();
    assert_eq!(benefits(&w, "FRA"), (a.0 + 1, a.1 + 50, a.2 - 100));
}
