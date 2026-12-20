// SPDX-License-Identifier: GPL-3.0-only

use augustus_core::{
    CelestialSeat, DirtyDomains, GameDate, ModifierKey, Money, SavedGame, Simulation, World,
    debug::{DebugCommand, DebugContext, execute_debug},
};
use augustus_eu4::{
    content::{ContentLayer, ContentStack, LayerKind, MountSource},
    world::OpeningWorld,
};
use std::fs;

fn opening(enabled: bool, date: &str, mandate: i32) -> OpeningWorld {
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
