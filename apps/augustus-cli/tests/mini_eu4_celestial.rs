// SPDX-License-Identifier: GPL-3.0-only

use augustus_core::{
    CelestialSeat, CelestialSource, DirtyDomains, GameDate, ModifierKey, Money,
    SAVE_SCHEMA_VERSION, SaveCodec, SaveEnvelope, SavedGame, Simulation, World,
    debug::{DebugCommand, DebugContext, execute_debug},
};
use augustus_eu4::{
    content::{ContentLayer, ContentStack, LayerKind, MountSource},
    world::OpeningWorld,
};
use std::fs;

fn opening(enabled: bool, date: &str, mandate: i32) -> OpeningWorld {
    scenario(enabled, date, mandate, false, "")
}

fn scenario(enabled: bool, date: &str, mandate: i32, occupied: bool, extra: &str) -> OpeningWorld {
    let base = ContentStack::single_base(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/mini_eu4"
    ));
    let overlay = tempfile::tempdir().unwrap();
    let write = |file: &str, data: &str| {
        let path = overlay.path().join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, data).unwrap();
    };
    write(
        "common/defines/court.lua",
        &format!(
            r#"
        NDefines.NDiplomacy.CELESTIAL_EMPIRE_DEFAULT_INFLUENCE = {mandate}
        NDefines.NDiplomacy.CELESTIAL_EMPIRE_MODIFIER_THRESHOLD = 40
        NDefines.NDiplomacy.CELESTIAL_EMPIRE_MANDATE_PER_STABILITY = 0.48
        NDefines.NDiplomacy.CELESTIAL_EMPIRE_MANDATE_PER_5_LOANS = -0.6
        NDefines.NDiplomacy.CELESTIAL_EMPIRE_MANDATE_PER_HUNDRED_TRIBUTARY_DEV = 0.12
        NDefines.NDiplomacy.CELESTIAL_EMPIRE_MANDATE_PER_STATE_WITH_PROSPERITY = 1.2
        NDefines.NDiplomacy.CELESTIAL_EMPIRE_MANDATE_PER_HUNDRED_DEVASTATION = -24
        NDefines.NCountry.PROSPERITY_INCREASE_SIZE = 100
        NDefines.NCountry.PROSPERITY_MONTHLY_DECLINE = -7
        NDefines.NMilitary.CONTROL_DEVASTATION_IMPACT = -60
        NDefines.NGovernment.GOVERNMENT_REFORM_BASE_COST = 15
        NDefines.NGovernment.GOVERNMENT_REFORM_COST_INCREASE = 5
        NDefines.NGovernment.GOVERNMENT_REFORM_YEARLY_BASE_PROGRESS = 7
        NDefines.NGovernment.GOVERNMENT_REFORM_CHANGE_PROGRESS_COST = 6
    "#
        ),
    );
    write(
        "common/governments/court.txt",
        "monarchy = { basic_reform = crown reform_levels = { office = { reforms = { council } } } }",
    );
    write(
        "common/government_reforms/court.txt",
        r#"
        crown = { basic_reform = yes monarchy = yes }
        council = {
            conditional = {
                allow = { OR = { AND = { is_emperor_of_china = yes stability = -2 } stability = 3 } }
                has_meritocracy = yes
            }
            modifiers = { legitimacy = -1.2 }
        }
    "#,
    );
    write(
        "common/government_ranks/court.txt",
        "2 = { max_absolutism = 2 }",
    );
    for (file, capital) in [("FRA - Fen", 2), ("ENG - Ember", 5)] {
        write(
            &format!("history/countries/{file}.txt"),
            &format!(
                r#"
            government = monarchy
            add_government_reform = council
            capital = {capital}
            technology_group = belt
            1444.1.1 = {{ monarch = {{ name = Elder adm = 1 dip = 1 mil = 1 birth_date = 1320.1.1 }} }}
        "#
            ),
        );
    }
    write(
        "history/diplomacy/celestial_empire.txt",
        "1444.1.1 = { celestial_emperor = FRA } 1444.11.12 = { celestial_emperor = ENG }",
    );
    write(
        "common/subject_types/court.txt",
        "tributary_state = { can_send_tribute = yes }",
    );
    write(
        "history/diplomacy/court.txt",
        "dependency = { first = FRA second = ENG subject_type = tributary_state start_date = 1444.1.1 }",
    );
    write(
        "common/static_modifiers/zz_court.txt",
        r#"
        occupied = { local_monthly_devastation = 25 }
        base_values = { meritocracy = -0.001 }
        positive_mandate = { global_unrest = -3 }
        negative_mandate = { global_unrest = 2 meritocracy = -2 }
        meritocracy = { reform_progress_growth = 0.4 }
        legitimacy = { global_unrest = -4 }
    "#,
    );
    write(
        "common/triggered_modifiers/court.txt",
        r#"
        lost_city = { potential = { has_reform = council } trigger = { NOT = { controls = 1 } } imperial_mandate = -0.03 }
    "#,
    );
    write(
        "common/event_modifiers/court.txt",
        "brief = { imperial_mandate = 3 meritocracy = 4 } lasting = { imperial_mandate = 0.07 meritocracy = -1.2 }",
    );
    // 调整直属朝贡国发展，转让一省后从 101 降到 82。
    write(
        "history/provinces/4 - Rose.txt",
        "owner = ENG controller = ENG add_core = ENG base_tax = 22 base_production = 21 base_manpower = 20 trade_goods = reed",
    );
    write(
        "map/area.txt",
        "north = { 1 2 4 } south = { 3 } east = { 5 6 }",
    );
    if occupied {
        write(
            "history/provinces/1 - Dawn.txt",
            "owner = FRA controller = ENG add_core = FRA base_tax = 8 base_production = 6 base_manpower = 6 trade_goods = reed",
        );
    }
    if !extra.is_empty() {
        write("common/static_modifiers/zzz_accounts.txt", extra);
        write(
            "common/event_modifiers/accounts.txt",
            "shock = { yearly_corruption = 1300 } drift = { yearly_corruption = 0.01 }",
        );
        write(
            "common/triggered_modifiers/accounts.txt",
            "clean = { trigger = { NOT = { corruption = 1 } } imperial_mandate = 0.25 }",
        );
    }
    let mut layers = base.layers().to_vec();
    layers.push(ContentLayer {
        id: "Mandate of Heaven".into(),
        kind: if enabled {
            LayerKind::Dlc
        } else {
            LayerKind::Mod
        },
        source: MountSource::Directory(overlay.path().into()),
        replace_paths: vec![],
    });
    OpeningWorld::load_requested(&ContentStack::from_layers(layers), Some(date), None, None)
        .unwrap()
        .0
}

fn debug(world: &mut World, sim: &mut Simulation, command: DebugCommand) {
    let mut player = Some("FRA".into());
    let mut tainted = false;
    let mut ctx = DebugContext::when_enabled(true, world, sim, &mut player, &mut tainted).unwrap();
    execute_debug(&mut ctx, command).unwrap();
}

fn transfer(province: u32, tag: &str) -> DebugCommand {
    DebugCommand::OwnProvince {
        province,
        country: Some(tag.into()),
        with_core: true,
    }
}

#[test]
fn celestial_seat_follows_opening_and_survives_succession_but_not_extinction() {
    let disabled = opening(false, "1444.11.11", 70);
    assert_eq!(disabled.state().celestial().seat, CelestialSeat::Disabled);
    assert_eq!(disabled.state().meritocracy("FRA"), None);
    let late = opening(true, "1444.11.12", 70);
    assert_eq!(late.state().celestial_emperor(), Some("ENG"));
    let first = opening(true, "1444.11.11", 70);
    let mut w = first.state().clone();
    let mut sim = Simulation::new(first.start_date());
    assert_eq!(w.celestial_emperor(), Some("FRA"));
    assert_eq!(w.meritocracy("FRA"), Some(100.into()));
    assert_eq!(w.meritocracy("ENG"), None);
    assert_eq!(w.has_reform("ENG", "council"), Some(true));
    assert_eq!(w.political_changes("FRA").unwrap().2, 0);
    assert_eq!(w.political_changes("ENG").unwrap().2, -100);
    assert_eq!(
        w.country("FRA").unwrap().monarch.as_ref().unwrap().name,
        "Elder"
    );
    sim.advance_days(&mut w, 20, None);
    assert_ne!(
        w.country("FRA").unwrap().monarch.as_ref().unwrap().name,
        "Elder"
    );
    assert_eq!(w.celestial_emperor(), Some("FRA"));
    assert_eq!(
        w.country("FRA").unwrap().legitimacy_milli,
        first.state().country("FRA").unwrap().legitimacy_milli
    );
    let before = w.meritocracy("FRA").unwrap();
    assert!(before < Money::from(100));
    let stability = |tag: &str, value| DebugCommand::SetStability {
        country: Some(tag.into()),
        value,
    };
    debug(&mut w, &mut sim, stability("FRA", -3));
    assert_eq!(w.celestial_emperor(), Some("FRA"));
    assert_eq!(w.meritocracy("FRA"), None);
    assert_eq!(w.political_changes("FRA").unwrap().2, -100);
    debug(&mut w, &mut sim, stability("FRA", 0));
    assert_eq!(w.meritocracy("FRA"), Some(before));
    debug(&mut w, &mut sim, stability("ENG", 3));
    assert_eq!(w.meritocracy("ENG"), Some(Money::ZERO));
    assert_eq!(w.celestial_emperor(), Some("FRA"));
    w.take_change_log();
    for id in 1..=3 {
        debug(&mut w, &mut sim, transfer(id, "ENG"));
    }
    assert_eq!(w.celestial().seat, CelestialSeat::Dismantled);
    assert!(w.change_log().domains.contains(DirtyDomains::CELESTIAL));
    assert_eq!(w.meritocracy("FRA"), None);
    debug(&mut w, &mut sim, transfer(1, "FRA"));
    let restored = SavedGame::capture(&w, &sim, "ENG")
        .restore(first.state())
        .unwrap();
    assert_eq!(restored.world.celestial().seat, CelestialSeat::Dismantled);
    assert_eq!(restored.world.mandate(), None);
}

#[test]
fn celestial_month_excludes_expiring_effects_and_preserves_fractional_income_on_reload() {
    let first = opening(true, "1444.11.11", 70);
    let date = first.start_date();
    let mut sim = Simulation::new(date);
    let mut w = first.state().clone().with_initial_country_modifiers(
        [(
            "FRA".into(),
            vec![
                ("brief".into(), GameDate::new(1444, 12, 1)),
                ("lasting".into(), GameDate::new(1444, 12, 2)),
            ],
        )]
        .into(),
    );
    assert_eq!(
        w.country_modifier_breakdown("FRA", ModifierKey::MonthlyMandate)
            .unwrap()
            .flat_total,
        Money::new(307, 2)
    );
    let forecast = w.next_mandate_month().unwrap();
    assert_eq!(forecast.credited, Money::new(801, 4));
    let merit = w.next_meritocracy_month("FRA").unwrap();
    assert_eq!(merit.credited, Money::new(-100083, 6));
    sim.advance_days(&mut w, 20, None);
    assert_eq!(w.mandate(), Some(forecast.closing));
    assert_eq!(
        w.celestial().meritocracy["FRA"].last_month.as_ref(),
        Some(&merit)
    );
    assert_eq!(w.next_mandate_month().unwrap().credited, Money::new(101, 4));
    let restored = SavedGame::capture(&w, &sim, "FRA")
        .restore(first.state())
        .unwrap();
    assert_eq!(restored.world.celestial(), w.celestial());
    w = restored.world;
    sim.advance_days(&mut w, 335, None);
    assert_eq!(w.meritocracy("FRA"), Some(Money::new(99899, 3)));
}

#[test]
fn mandate_uses_whole_loan_groups_current_land_and_positive_stability() {
    let first = opening(true, "1444.11.11", 40);
    let date = first.start_date();
    let mut sim = Simulation::new(date);
    let mut w = first.state().clone();
    assert_eq!(
        w.country_modifier_breakdown("FRA", ModifierKey::GlobalUnrest)
            .unwrap()
            .flat_total,
        Money::ZERO
    );
    for (value, credit) in [(-2, 101), (1, 501)] {
        debug(
            &mut w,
            &mut sim,
            DebugCommand::SetStability {
                country: None,
                value,
            },
        );
        assert_eq!(
            w.next_mandate_month().unwrap().credited,
            Money::new(credit, 4)
        );
    }
    for i in 1..=10 {
        w.take_loan("FRA", date).unwrap();
        let expected = match i {
            1..=4 => 501,
            5..=9 => 1,
            _ => -499,
        };
        assert_eq!(
            w.next_mandate_month().unwrap().credited,
            Money::new(expected, 4)
        );
    }
    assert_eq!(w.tributary_development("FRA"), 101);
    debug(&mut w, &mut sim, transfer(5, "FRA"));
    assert_eq!(w.tributary_development("FRA"), 82);
    assert_eq!(
        w.next_mandate_month().unwrap().credited,
        Money::new(-518, 4)
    );
    debug(&mut w, &mut sim, transfer(1, "ENG"));
    assert!(w.next_mandate_month().unwrap().credited < Money::new(-7, 2));
    let high = opening(true, "1444.11.11", 100);
    assert_eq!(
        high.state().next_mandate_month().unwrap().credited,
        Money::ZERO
    );
    assert_eq!(
        high.state()
            .country_modifier_breakdown("FRA", ModifierKey::GlobalUnrest)
            .unwrap()
            .flat_total,
        Money::from(-3)
    );
    let low = opening(true, "1444.11.11", 0);
    let mut w = low.state().clone();
    debug(&mut w, &mut sim, transfer(1, "ENG"));
    assert_eq!(w.next_mandate_month().unwrap().credited, Money::ZERO);
    assert_eq!(
        w.next_meritocracy_month("FRA").unwrap().credited,
        Money::new(-166750, 6)
    );
}

#[test]
fn occupation_costs_mandate_only_in_the_owners_states() {
    let first = scenario(true, "1444.11.11", 70, true, "");
    let mut sim = Simulation::new(first.start_date());
    let mut w = first.state().clone();
    let initial = w.next_mandate_month().unwrap();
    sim.advance_days(&mut w, 20, None);
    assert_eq!(w.mandate(), Some(initial.closing));
    let forecast = w.next_mandate_month().unwrap();
    assert_eq!(forecast.change - initial.change, Money::new(-1, 1));
    assert_eq!(w.province_devastation(1), Some(Money::from(25)));
    assert_eq!(w.province_devastation(2), Some(Money::ZERO));
    let damage = |world: &World| {
        let month = world.next_mandate_month().unwrap();
        let entries: Vec<_> = month
            .sources
            .iter()
            .filter(|s| s.source == CelestialSource::DevastatedDevelopment)
            .collect();
        assert_eq!(entries.len(), 1);
        entries[0].amount()
    };
    assert_eq!(damage(&w), Money::new(-12, 1));
    sim.advance_days(&mut w, 31, None);
    assert_eq!(w.mandate(), Some(forecast.closing));
    assert_eq!(damage(&w), Money::new(-24, 1));

    w = w.with_diplomacy(Default::default());
    let save = SaveEnvelope {
        schema_version: SAVE_SCHEMA_VERSION,
        module_id: "eu4".into(),
        content_root: "mini".into(),
        debug_tainted: false,
        opening_date: first.start_date(),
        game: SavedGame::capture(&w, &sim, "FRA"),
    };
    let mut restored = SaveCodec::decode_json(&SaveCodec::encode_json(&save).unwrap())
        .unwrap()
        .game
        .restore(first.state())
        .unwrap();
    sim.advance_days(&mut w, 90, None);
    restored
        .simulation
        .advance_days(&mut restored.world, 90, None);
    assert_eq!(restored.world.next_mandate_month(), w.next_mandate_month());
    assert_eq!(w.province_devastation(1), Some(Money::from(100)));
    use augustus_core::{
        LedgerPolicy,
        query::{QueryRequest, QueryResponse},
        sync::SeatSyncTarget,
    };
    let date = sim.clock().date();
    let income = |world: &World, fog: &[u8]| {
        let QueryResponse::Celestial(view) = world.execute_query(
            &SeatSyncTarget::Country("FRA".into()),
            fog,
            LedgerPolicy::Standard,
            date,
            &QueryRequest::Celestial,
        ) else {
            panic!("expected celestial query")
        };
        view.private.unwrap().mandate_income
    };
    let mut shadow = w.clone();
    let (baseline, _) = w.extract_seat_baseline(
        SeatSyncTarget::Observer {
            focus: Some("FRA".into()),
        },
        &[0, 2, 2, 2, 2, 2, 2],
        augustus_core::sync::SeatFrame {
            date,
            humans: &[],
            events: &[],
        },
    );
    shadow
        .apply_authoritative_baseline(first.state(), &baseline)
        .unwrap();
    assert_eq!(shadow.mandate(), w.mandate());
    assert!(w.is_state("FRA", "north") && !shadow.is_state("FRA", "north"));
    assert_eq!(shadow.province_devastation(1), None);
    let hidden = &[0, 0, 1, 1, 1, 1, 1];
    assert!(income(&w, hidden).is_none());
    debug(&mut w, &mut sim, transfer(1, "ENG"));
    assert!(income(&w, &[1; 7]).unwrap().last.is_some());
    let projected = income(&w, hidden).unwrap();
    assert!(projected.last.is_none() && projected.next.is_some());
    assert_eq!(damage(&w), Money::ZERO);
    assert_eq!(w.province_devastation(1), Some(Money::from(100)));
    sim.advance_days(&mut w, 30, None);
    assert_eq!(w.province_devastation(1), Some(Money::from(95)));
    debug(&mut w, &mut sim, transfer(1, "FRA"));
    assert_eq!(damage(&w), Money::new(-456, 2));
    sim.advance_days(&mut w, 620, None);
    assert_eq!(w.province_devastation(1), Some(Money::ZERO));
    assert_eq!(damage(&w), Money::ZERO);

    let disabled = scenario(false, "1444.11.11", 70, true, "");
    let mut w = disabled.state().clone();
    Simulation::new(disabled.start_date()).advance_days(&mut w, 20, None);
    assert_eq!(w.province_devastation(1), Some(Money::from(25)));
    assert!(w.is_state("FRA", "south"));
    assert_eq!(w.state_prosperity("FRA", "north"), None);
    assert!(w.next_mandate_month().is_none());
}

#[test]
fn prosperity_tracks_shared_areas_stability_and_the_loss_of_a_state() {
    let first = scenario(true, "1444.11.11", 70, true, "");
    let mut sim = Simulation::new(first.start_date());
    let mut w = first.state().clone();
    let stability = |value| DebugCommand::SetStability {
        country: None,
        value,
    };
    debug(&mut w, &mut sim, stability(1));
    debug(
        &mut w,
        &mut sim,
        DebugCommand::SetStability {
            country: Some("ENG".into()),
            value: 1,
        },
    );
    let full = Some(Money::from(100));
    for _ in 0..36 {
        sim.advance_days(&mut w, 31, None);
        if w.state_prosperity("FRA", "south") == full && w.state_prosperity("ENG", "north") == full
        {
            break;
        }
    }
    assert_eq!(w.state_prosperity("FRA", "north"), Some(Money::ZERO));
    assert_eq!(w.state_prosperity("ENG", "north"), full);
    let mut loaded = SavedGame::capture(&w, &sim, "FRA")
        .restore(first.state())
        .unwrap();
    debug(
        &mut loaded.world,
        &mut loaded.simulation,
        transfer(1, "ENG"),
    );
    loaded.simulation.advance_days(&mut loaded.world, 31, None);
    assert_eq!(
        loaded.world.state_prosperity("ENG", "north"),
        Some(Money::from(93))
    );
    assert_eq!(w.state_prosperity("FRA", "south"), full);
    let bonus = |world: &World| {
        world
            .next_mandate_month()
            .unwrap()
            .sources
            .into_iter()
            .filter(|s| s.source == CelestialSource::ProsperousStates)
            .map(|s| s.amount())
            .sum::<Money>()
    };
    assert_eq!(bonus(&w), Money::new(12, 1));
    debug(&mut w, &mut sim, stability(0));
    sim.advance_days(&mut w, 31, None);
    assert_eq!(w.state_prosperity("FRA", "south"), full);
    debug(&mut w, &mut sim, stability(-1));
    sim.advance_days(&mut w, 31, None);
    assert_eq!(w.state_prosperity("FRA", "south"), Some(Money::from(93)));
    assert_eq!(bonus(&w), Money::ZERO);
    debug(&mut w, &mut sim, transfer(3, "ENG"));
    assert_eq!(w.state_prosperity("ENG", "south"), None);
    assert_eq!(w.state_prosperity("FRA", "south"), None);
    debug(&mut w, &mut sim, transfer(3, "FRA"));
    assert_eq!(w.state_prosperity("FRA", "south"), None);
    for id in 1..=2 {
        debug(&mut w, &mut sim, transfer(id, "ENG"));
    }
    assert!(w.is_state("FRA", "south"));
    debug(&mut w, &mut sim, transfer(3, "ENG"));
    assert!(!w.is_state("FRA", "south"));
    assert_eq!(w.state_prosperity("FRA", "north"), None);
    assert!(w.next_mandate_month().is_none());
}

#[test]
fn corruption_uses_opening_merit_and_only_changes_next_months_mandate() {
    let first = scenario(
        true,
        "1444.11.11",
        40,
        false,
        r#"
        base_values = { meritocracy = -900 }
        low_meritocracy = { yearly_corruption = 24 }
        corruption = { imperial_mandate = -2 global_unrest = -10 all_power_cost = 0.5 }
        positive_stability = { yearly_corruption = -24 }
    "#,
    );
    let mut w = first.state().clone();
    let mut sim = Simulation::new(first.start_date());
    let forecast = |w: &World| w.next_corruption_month("FRA").unwrap();
    assert_eq!(forecast(&w).change, Money::ZERO);
    let clean = w.next_mandate_month().unwrap().change;
    sim.advance_days(&mut w, 20, None);
    assert_eq!(w.meritocracy("FRA"), Some(25.into()));
    assert_eq!(w.corruption("FRA"), Some(Money::ZERO));
    let projected = forecast(&w);
    assert_eq!(projected, forecast(&w));
    assert_eq!(projected.closing, Money::ONE);
    let mandate = w.next_mandate_month().unwrap();
    assert_eq!(mandate.change, clean);
    sim.advance_days(&mut w, 31, None);
    assert_eq!(w.mandate(), Some(mandate.closing));
    assert_eq!(w.corruption("FRA"), Some(projected.closing));
    // 恰好 1 时失去低腐败奖励，同时按期初余额折算月天命。
    assert_eq!(
        w.next_mandate_month().unwrap().change,
        clean - Money::new(27, 2)
    );
    assert_eq!(
        w.country_modifier_breakdown("FRA", ModifierKey::AllPowerCost)
            .unwrap()
            .permille_total,
        5
    );
    debug(
        &mut w,
        &mut sim,
        DebugCommand::SetStability {
            country: None,
            value: 2,
        },
    );
    assert_eq!(forecast(&w).credited, -Money::ONE);
    sim.advance_days(&mut w, 31, None);
    assert_eq!(w.corruption("FRA"), Some(Money::ZERO));
    assert_eq!(forecast(&w).credited, Money::ZERO);
}

#[test]
fn corruption_without_mandate_respects_expiry_caps_and_save_carry() {
    let first = scenario(
        false,
        "1444.11.11",
        40,
        false,
        r#"
        low_meritocracy = { yearly_corruption = 12 }
        corruption = { all_power_cost = 0.4 }
    "#,
    );
    let mut sim = Simulation::new(first.start_date());
    let mut w = first.state().clone().with_initial_country_modifiers(
        [
            (
                "FRA".into(),
                vec![
                    ("shock".into(), GameDate::new(1444, 12, 1)),
                    ("drift".into(), None),
                ],
            ),
            (
                "ENG".into(),
                vec![
                    ("shock".into(), GameDate::new(1444, 12, 2)),
                    ("drift".into(), None),
                ],
            ),
        ]
        .into(),
    );
    let forecast = w.next_corruption_month("FRA").unwrap();
    assert_eq!(forecast.closing, Money::new(833, 6));
    sim.advance_days(&mut w, 20, None);
    assert_eq!(w.corruption("FRA"), Some(forecast.closing));
    assert_eq!(w.corruption("ENG"), Some(100.into()));
    assert_eq!(
        w.country_modifier_breakdown("ENG", ModifierKey::AllPowerCost)
            .unwrap()
            .permille_total,
        400
    );
    assert_eq!(w.next_corruption_month("ENG").unwrap().carried, Money::ZERO);
    assert_eq!(w.mandate(), None);
    use augustus_core::sync::{SeatFrame, SeatSyncTarget};
    let mut shadow = w.clone();
    let (baseline, _) = w.extract_seat_baseline(
        SeatSyncTarget::Country("FRA".into()),
        &w.visibility_for(Some("FRA")),
        SeatFrame {
            date: sim.clock().date(),
            humans: &["FRA"],
            events: &[],
        },
    );
    shadow
        .apply_authoritative_baseline(first.state(), &baseline)
        .unwrap();
    for tag in ["FRA", "ENG"] {
        assert_eq!(shadow.corruption(tag), None);
        assert_eq!(shadow.next_corruption_month(tag), None);
    }
    let bytes = SaveCodec::encode_json(&SaveEnvelope {
        schema_version: SAVE_SCHEMA_VERSION,
        module_id: "eu4".into(),
        content_root: "mini".into(),
        debug_tainted: false,
        opening_date: first.start_date(),
        game: SavedGame::capture(&w, &sim, "FRA"),
    })
    .unwrap();
    let restored = SaveCodec::decode_json(&bytes)
        .unwrap()
        .game
        .restore(first.state())
        .unwrap();
    assert_eq!(
        restored.world.next_corruption_month("FRA"),
        w.next_corruption_month("FRA")
    );
    w = restored.world;
    sim = restored.simulation;
    sim.advance_days(&mut w, 62, None);
    assert_eq!(w.corruption("FRA"), Some(Money::new(25, 4)));
}
