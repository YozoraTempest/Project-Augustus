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
    w.execute(
        Command::FabricateClaim {
            country: "FRA".into(),
            target: "ENG".into(),
            province,
        },
        date,
    )
    .unwrap();
    let assigned = w.diplomacy().diplomat_pool("FRA");
    assert_ne!(assigned, busy);
    let save = SaveEnvelope {
        schema_version: SAVE_SCHEMA_VERSION,
        module_id: "eu4".into(),
        content_root: "mini".into(),
        debug_tainted: false,
        opening_date: date,
        game: SavedGame::capture(&w, &sim, "FRA"),
    };
    let restored = SaveCodec::decode_json(&SaveCodec::encode_json(&save).unwrap()).unwrap();
    w = restored.game.restore(first.state()).unwrap().world;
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
