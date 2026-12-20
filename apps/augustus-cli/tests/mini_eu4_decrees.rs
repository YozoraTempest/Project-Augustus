// SPDX-License-Identifier: GPL-3.0-only

use augustus_core::{
    CelestialBlock as Block, Command, CommandError, GameDate, ModifierKey,
    MonarchPowerKind as Power, Money, SavedGame, Simulation, World,
    debug::{DebugCommand, DebugContext, execute_debug},
};
use augustus_eu4::{
    content::{ContentLayer, ContentStack, LayerKind, MountSource},
    world::OpeningWorld,
};
use std::fs;

const SCHOOL: &str = "fund_new_centers_of_education_decree";
const NAME: &str = "proclaim_dynastic_name_decree";

fn opening(parameters: &str, school: &str) -> OpeningWorld {
    let base = ContentStack::single_base(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/mini_eu4"
    ));
    let overlay = tempfile::tempdir().unwrap();
    let actions = format!(
        r#"
        {SCHOOL} = {{ cost = 15 duration = 2 modifier = {{ {school} }} }}
        {NAME} = {{ cost = 100 duration = 3 modifier = {{ all_estate_loyalty_equilibrium = 0.07 imperial_mandate = 0.03 }} }}
        other = {{ cost = 1 duration = 1 modifier = {{ technology_cost = -0.06 }} }}
    "#
    );
    for (file, data) in [
        (
            "common/governments/council.txt",
            "monarchy = { basic_reform = crown }",
        ),
        (
            "common/government_reforms/crown.txt",
            "crown = { basic_reform = yes monarchy = yes has_meritocracy = yes }",
        ),
        (
            "history/countries/FRA - Fen.txt",
            "capital = 2 technology_group = belt government = monarchy",
        ),
        (
            "history/diplomacy/celestial_empire.txt",
            "1444.1.1 = { celestial_emperor = FRA }",
        ),
        (
            "common/defines/seat.lua",
            "NDefines.NDiplomacy.CELESTIAL_EMPIRE_DEFAULT_INFLUENCE = 60\nNDefines.NCountry.ESTATE_DEFAULT_LOYALTY = 50",
        ),
        ("common/defines/grant.lua", parameters),
        ("common/decrees/grants.txt", &actions),
        (
            "common/technologies/adm.txt",
            "technology = { year = 1444 } technology = { year = 1444 }",
        ),
        (
            "common/institutions/ink.txt",
            "ink = { historical_start_date = 1400.1.1 history = { province_id = 4 } can_embrace = {} embracement_speed = { modifier = { factor = 12 } } }",
        ),
        ("common/estates/guilds.txt", "estate_a = {} estate_b = {}"),
    ] {
        let path = overlay.path().join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, data).unwrap();
    }
    let mut layers = base.layers().to_vec();
    layers.push(ContentLayer {
        id: "Mandate of Heaven".into(),
        kind: LayerKind::Dlc,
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

const PARAMS: &str = "NDefines.NCountry.PS_STRENGTHEN_GOVERNMENT = 37\nNDefines.NCountry.STRENGTHEN_GOVERNMENT_MERITOCRACY = 9";
const RULES: &str = "technology_cost = -0.15 global_institution_spread = 0.5";

fn debug(world: &mut World, sim: &mut Simulation, command: DebugCommand) {
    let mut player = Some("FRA".into());
    let mut tainted = false;
    let mut ctx = DebugContext::when_enabled(true, world, sim, &mut player, &mut tainted).unwrap();
    execute_debug(&mut ctx, command).unwrap();
}

fn issue(world: &World, id: &str, date: GameDate) -> Command {
    Command::EnactCelestialDecree {
        country: "FRA".into(),
        expected: world.quote_celestial_decree("FRA", id, date).unwrap(),
    }
}

#[test]
fn education_changes_technology_payment_and_spread_until_expiry() {
    let first = opening(PARAMS, RULES);
    let date = first.start_date();
    let mut w = first.state().clone();
    let mut sim = Simulation::new(date);
    sim.advance_days(&mut w, 19, None);
    let date = sim.clock().date();
    debug(
        &mut w,
        &mut sim,
        DebugCommand::AddPower {
            country: None,
            kind: Power::Adm,
            amount: 500,
        },
    );
    let price = |w: &World, at| w.quote_technology("FRA", Power::Adm, at).unwrap();
    let growth = |w: &World, at| w.institution_monthly_growth(2, "ink", at);
    let base = price(&w, sim.clock().date());
    assert_eq!(growth(&w, sim.clock().date()), 1000);
    let order = issue(&w, SCHOOL, date);
    let other = issue(&w, NAME, date);
    w.execute(order.clone(), date).unwrap();
    assert_eq!(w.meritocracy("FRA"), Some(85.into()));
    for command in [order, other] {
        assert_eq!(
            w.execute(command, date),
            Err(CommandError::Celestial(Block::ActiveDecree))
        );
    }
    assert_eq!(growth(&w, sim.clock().date()), 1500);
    assert_eq!(w.institution_monthly_growth(5, "ink", date), 1000);
    let discounted = price(&w, sim.clock().date());
    assert!(discounted.cost < base.cost);
    let advance = |quoted_cost| Command::AdvanceTechnology {
        country: "FRA".into(),
        branch: Power::Adm,
        level: discounted.next_level,
        quoted_cost,
    };
    let mut paid = w.clone();
    assert!(paid.execute(advance(base.cost), date).is_err());
    paid.execute(advance(discounted.cost), date).unwrap();
    assert_eq!(
        paid.country("FRA").unwrap().monarch_power.adm,
        base.available - discounted.cost
    );
    sim.advance_days(&mut w, 1, None);
    assert_eq!(w.institutions().progress(2, "ink"), 1500);
    w = SavedGame::capture(&w, &sim, "FRA")
        .restore(first.state())
        .unwrap()
        .world;
    assert_eq!(growth(&w, sim.clock().date()), 1500);
    sim.advance_days(&mut w, 1, None);
    assert!(w.active_celestial_decree().is_none());
    assert_eq!(growth(&w, sim.clock().date()), 1000);
    assert_eq!(price(&w, sim.clock().date()).cost, base.cost);
    assert_eq!(
        w.quote_celestial_decree("FRA", NAME, sim.clock().date()),
        Err(Block::InsufficientMeritocracy)
    );
}

#[test]
fn government_requotes_each_payment_and_caps_the_last_gain_before_reissue() {
    let first = opening(PARAMS, RULES);
    let date = first.start_date();
    let mut w = first.state().clone();
    let mut sim = Simulation::new(date);
    let mil = |w: &World| w.country("FRA").unwrap().monarch_power.mil;
    let add = |amount| DebugCommand::AddPower {
        country: None,
        kind: Power::Mil,
        amount,
    };
    debug(&mut w, &mut sim, add(36 - mil(first.state()) as i32));
    assert_eq!(
        w.quote_strengthen_government("FRA", date),
        Err(Block::FullMeritocracy)
    );
    w.execute(issue(&w, SCHOOL, date), date).unwrap();
    assert_eq!(
        w.quote_strengthen_government("FRA", date),
        Err(Block::InsufficientMilitaryPower)
    );
    debug(&mut w, &mut sim, add(38));
    let strengthen = |w: &World| Command::StrengthenGovernment {
        country: "FRA".into(),
        expected: w.quote_strengthen_government("FRA", date).unwrap(),
    };
    let order = strengthen(&w);
    let mut wrong = w.quote_strengthen_government("FRA", date).unwrap();
    wrong.country = "ENG".into();
    assert_eq!(
        w.execute(
            Command::StrengthenGovernment {
                country: "FRA".into(),
                expected: wrong
            },
            date
        ),
        Err(CommandError::Celestial(Block::StaleQuote))
    );
    assert_eq!((mil(&w), w.meritocracy("FRA")), (74, Some(85.into())));
    w.execute(order.clone(), date).unwrap();
    assert_eq!((mil(&w), w.meritocracy("FRA")), (37, Some(94.into())));
    assert_eq!(
        w.execute(order, date),
        Err(CommandError::Celestial(Block::StaleQuote))
    );
    assert_eq!(
        w.quote_strengthen_government("FRA", date).unwrap().gain,
        Money::from(6)
    );
    w.execute(strengthen(&w), date).unwrap();
    assert_eq!((mil(&w), w.meritocracy("FRA")), (0, Some(100.into())));
    sim.advance_days(&mut w, 2, None);
    let now = sim.clock().date();
    w.execute(issue(&w, NAME, now), now).unwrap();
    assert_eq!(w.meritocracy("FRA"), Some(Money::ZERO));
}

#[test]
fn dynastic_decree_follows_the_seat_and_rejects_unsupported_or_stale_orders() {
    let first = opening("", "technology_cost = -0.1 unknown_grant = 1");
    verify_month_boundary(&first);
    let mut w = first.state().clone();
    let date = first.start_date();
    let mut sim = Simulation::new(date);
    for id in [SCHOOL, "other"] {
        assert_eq!(
            w.quote_celestial_decree("FRA", id, date),
            Err(Block::UnsupportedDecree)
        );
    }
    assert_eq!(
        w.quote_celestial_decree("ENG", NAME, date),
        Err(Block::NotEmperor)
    );
    assert_eq!(
        w.quote_strengthen_government("REB", date),
        Err(Block::NoMeritocracy)
    );
    let old = issue(&w, NAME, date);
    assert_eq!(
        w.execute(
            Command::EnactCelestialDecree {
                country: "ENG".into(),
                expected: w.quote_celestial_decree("FRA", NAME, date).unwrap()
            },
            date
        ),
        Err(CommandError::Celestial(Block::NotEmperor))
    );
    sim.advance_days(&mut w, 1, None);
    let now = sim.clock().date();
    assert_eq!(
        w.execute(old, now),
        Err(CommandError::Celestial(Block::StaleQuote))
    );
    let equilibrium =
        |w: &World, id: &str| w.estate_loyalty_equilibrium_milli("FRA", id, now).unwrap();
    let mandate = |w: &World| {
        w.country_modifier_breakdown("FRA", ModifierKey::MonthlyMandate)
            .unwrap()
            .flat_total
    };
    let before = mandate(&w);
    let original = w.clone();
    w.execute(issue(&w, NAME, now), now).unwrap();
    assert_eq!(
        w.quote_strengthen_government("FRA", now),
        Err(Block::MissingParameters)
    );
    assert_eq!(mandate(&w) - before, Money::new(3, 2));
    use augustus_core::{LedgerPolicy, QueryRequest, QueryResponse, sync::SeatSyncTarget};
    let QueryResponse::EstatesOverview(view) = w.execute_query(
        &SeatSyncTarget::Country("FRA".into()),
        &[],
        LedgerPolicy::Standard,
        now,
        &QueryRequest::EstatesOverview,
    ) else {
        panic!("missing estates")
    };
    for id in ["estate_a", "estate_b"] {
        let slot = view.estates.iter().find(|e| e.estate_id == id).unwrap();
        assert_eq!(slot.loyalty_equilibrium_milli, equilibrium(&w, id));
        assert_eq!(equilibrium(&w, id), equilibrium(&original, id) + 7000);
    }
    for province in [1, 2, 3] {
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
    assert!(w.active_celestial_decree().is_none());
    assert_eq!(w.celestial_emperor(), None);
    assert_eq!(mandate(&w), Money::ZERO);
    assert_eq!(
        w.quote_celestial_decree("FRA", NAME, now),
        Err(Block::NotEmperor)
    );
}

fn verify_month_boundary(first: &OpeningWorld) {
    for (elapsed, credit) in [(17, Money::ZERO), (18, Money::new(3, 2))] {
        let mut sim = Simulation::new(first.start_date());
        let mut w = first.state().clone();
        sim.advance_days(&mut w, elapsed, None);
        let date = sim.clock().date();
        let without = w.next_mandate_month().unwrap();
        w.execute(issue(&w, NAME, date), date).unwrap();
        let forecast = w.next_mandate_month().unwrap();
        assert_eq!(forecast.closing, without.closing + credit);
        sim.advance_days(&mut w, 20 - elapsed, None);
        assert_eq!(sim.clock().date(), forecast.date);
        let loyalty = w.estates().countries["FRA"].slots["estate_a"].loyalty_milli;
        assert_eq!(
            loyalty > first.state().estates().countries["FRA"].slots["estate_a"].loyalty_milli,
            credit > Money::ZERO
        );
        assert_eq!(w.mandate(), Some(forecast.closing));
        assert_eq!(w.active_celestial_decree().is_some(), credit > Money::ZERO);
    }
}
