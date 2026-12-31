// SPDX-License-Identifier: GPL-3.0-only
use super::*;
use augustus_core::{
    Command, DevelopmentKind, GameDate, NavalRules, SavedGame, ShipDefinition, ShipKind,
    Simulation, UnitKind, World,
};

fn game(rules: &str) -> OpeningWorld {
    let (extra, _files) = layer("district", &[
        linked_policy::TERMS,
        ("common/policies/terms.txt","district = { monarch_power = ADM potential = { always = yes } allow = { always = yes } global_unrest = -1 development_cost = -0.2 effect = {} removed_effect = {} ai_will_do = { factor = 0 } }"),
        ("common/static_modifiers/z_district.txt", rules),
        ("common/defines/z.lua", "NDefines.NCountry.PS_IMPROVE_PROVINCE_BASE = 50
            NDefines.NCountry.RECENT_UPRISING_IN_MONTHS = 2
            NDefines.NCountry.UNREST_REVOLT_FACTOR = 100"),
        ("common/country_tags/locals.txt", "REB = \"countries/Local.txt\""),
        ("common/countries/Local.txt","color = { 10 15 10 }"),
        ("history/countries/REB - Local.txt","technology_group = belt"),
        ("common/rebel_types/local.txt", "particularist_rebels = { infantry = 1 handle_action_negotiate = yes }"),
        ("common/event_modifiers/local.txt", "protest = { local_unrest = 2.5 } quiet = { local_unrest = -4 }"),
        ("decisions/local.txt", "country_decisions = {
          fund = { ai_will_do = { factor = 0 } effect = { add_mil_power = 400 add_dip_power = 400 add_treasury = 500 } }
          protest = { ai_will_do = { factor = 0 } effect = { 1 = { add_province_modifier = { name = protest duration = 600 } } } }
          quiet = { ai_will_do = { factor = 0 } effect = { 1 = { add_province_modifier = { name = quiet duration = 5 } } } }
          devolve = { ai_will_do = { factor = 0 } effect = { 1 = { add_local_autonomy = 40 } } }
        }"),
    ]);
    opening(&stack(&[extra])).unwrap()
}

fn enact(w: &mut World, d: GameDate, name: &str) {
    w.execute(
        Command::EnactDecision {
            country: "FRA".into(),
            decision_id: name.into(),
        },
        d,
    )
    .unwrap();
}

fn grow() -> Command {
    Command::DevelopProvince {
        country: "FRA".into(),
        province: 1,
        kind: DevelopmentKind::Production,
    }
}

fn price(w: &World) -> u32 {
    w.quote_develop_province("FRA", 1, DevelopmentKind::Production)
        .unwrap()
}

#[test]
fn replaces_development_bands_and_preserves_goods() {
    for (field, first, next) in [
        ("local_development_cost = 0.04", 70, 74),
        ("local_development_cost = -0.02", 40, 38),
        ("local_development_cost = 0", 50, 50),
        ("", 50, 50),
    ] {
        let g = game(&format!(
            "development_scaled = {{ local_development_cost = 0.8 }}
            development_scaled = {{ {field} }}
            provincial_production_size = {{ trade_goods_size = 0.3 ship_recruit_speed = -0.02 }}"
        ));
        let d = g.start_date();
        let mut w = g.into_world();
        enact(&mut w, d, "fund");
        let dip = w.country("FRA").unwrap().monarch_power.dip;
        assert_eq!(price(&w), first);
        assert_eq!(w.goods_output(1).unwrap().quantity, Money::new(18, 1));
        w.execute(grow(), d).unwrap();
        assert_eq!(dip - w.country("FRA").unwrap().monarch_power.dip, first);
        assert_eq!(price(&w), next);
        assert_eq!(w.goods_output(1).unwrap().quantity, Money::new(21, 1));
        w.execute(grow(), d).unwrap();
        assert_eq!(
            dip - w.country("FRA").unwrap().monarch_power.dip,
            first + next
        );
    }
    assert_eq!(price(game("").state()), 65);
}

fn port(w: World) -> World {
    let model = ShipDefinition {
        id: "sloop".into(),
        kind: ShipKind::Light,
        dip_tech: 0,
        cost: Money::from(10),
        days: 100,
        sailors: 10,
        speed: Money::ONE,
        annual_maintenance: Money::ONE,
        hull: 10,
        cannons: 1,
        trade_power: Money::ONE,
    };
    w.with_naval_rules(NavalRules {
        ports: [(1, 6)].into(),
        ships: [(model.id.clone(), model)].into(),
        sailors_per_development: 10,
        recovery_months: 12,
        ..Default::default()
    })
}

const RATES: &str =
    "unrest = { local_tax_modifier = -0.04 regiment_recruit_speed = 0.1 ship_recruit_speed = 0.1 }
    provincial_production_size = { trade_goods_size = 0.3 ship_recruit_speed = -0.02 }";

#[test]
fn new_contracts_follow_positive_unrest_and_production() {
    let g = game(RATES);
    let d = g.start_date();
    let initial = port(g.into_world());
    let mut w = initial.clone();
    enact(&mut w, d, "fund");
    let order = |w: &mut World| {
        w.start_recruitment("FRA", 1, UnitKind::Infantry, d)
            .unwrap();
        w.execute(
            Command::BuildShip {
                country: "FRA".into(),
                province: 1,
                kind: ShipKind::Light,
            },
            d,
        )
        .unwrap();
    };
    order(&mut w);
    enact(&mut w, d, "protest");
    w.execute(grow(), d).unwrap();
    order(&mut w);
    let terms = |w: &World| {
        let army = w
            .recruitment_queue(1)
            .iter()
            .map(|r| r.started_on.days_until(r.completes_on))
            .collect::<Vec<_>>();
        let ships = w
            .ship_queue(1)
            .iter()
            .map(|r| r.task.started_on.days_until(r.task.completes_on))
            .collect::<Vec<_>>();
        assert_eq!(army, [24, 30]);
        assert_eq!(ships, [88, 111]);
    };
    terms(&w);
    enact(&mut w, d, "quiet");
    assert_eq!(w.recruitment_terms(1, UnitKind::Infantry).1, 24);
    assert_eq!(w.province_annual_tax(1), Some(Money::from(8)));
    let mut sim = Simulation::new(d);
    sim.advance_days(&mut w, 5, Some("FRA"));
    assert_eq!(w.recruitment_terms(1, UnitKind::Infantry).1, 30);
    terms(&w);
    let resumed = SavedGame::capture(&w, &sim, "FRA")
        .restore(&initial)
        .unwrap();
    terms(&resumed.world);
}

#[test]
fn ship_rates_keep_fractions_until_the_last_day() {
    for (size, unrest, days) in [
        (
            "ship_recruit_speed = 0.01",
            "ship_recruit_speed = -0.05",
            94,
        ),
        ("ship_recruit_speed = 0", "ship_recruit_speed = 0.001", 101),
        ("ship_recruit_speed = 0", "ship_recruit_speed = 0", 100),
        ("", "", 100),
    ] {
        let g = game(&format!(
            "{RATES}
            provincial_production_size = {{ {size} }} unrest = {{ {unrest} }}"
        ));
        let d = g.start_date();
        let mut w = port(g.into_world());
        enact(&mut w, d, "fund");
        enact(&mut w, d, "protest");
        w.execute(
            Command::BuildShip {
                country: "FRA".into(),
                province: 1,
                kind: ShipKind::Light,
            },
            d,
        )
        .unwrap();
        let task = &w.ship_queue(1)[0].task;
        assert_eq!(task.started_on.days_until(task.completes_on), days);
    }
}

#[test]
fn local_tax_is_additive_before_autonomy_and_paid() {
    let mut paid = vec![];
    for (field, tax, days) in [
        (
            "local_tax_modifier = -0.04 regiment_recruit_speed = 0.1",
            72,
            30,
        ),
        (
            "local_tax_modifier = 0.04 regiment_recruit_speed = -0.1",
            88,
            18,
        ),
        ("local_tax_modifier = 0 regiment_recruit_speed = 0", 80, 24),
        ("", 80, 24),
    ] {
        let g = game(&format!("{RATES} unrest = {{ {field} }}"));
        let d = g.start_date();
        let mut w = g.into_world();
        enact(&mut w, d, "protest");
        assert_eq!(w.province_annual_tax(1), Some(Money::new(tax, 1)));
        assert_eq!(w.recruitment_terms(1, UnitKind::Infantry).1, days);
        enact(&mut w, d, "devolve");
        assert_eq!(w.province_annual_tax(1), Some(Money::new(tax * 6, 2)));
        let mut sim = Simulation::new(d);
        sim.advance_days(&mut w, 20, Some("FRA"));
        let f = &w.country("FRA").unwrap().finances;
        paid.push(f.last_settlement().unwrap().tax);
    }
    eprintln!("paid tax {paid:?}");
    assert!(paid[0] < paid[2] && paid[2] < paid[1]);
    assert_eq!(paid[2], paid[3]);
}

#[test]
fn defense_requires_a_core_and_the_owners_group() {
    let (extra, _files) = layer(
        "defense",
        &[
            (
                "common/static_modifiers/defense.txt",
                "national_defense = { local_unrest = -4 }",
            ),
            (
                "common/cultures/local.txt",
                "coast = { fen = { } shore = { } } hills = { peak = { } }",
            ),
            (
                "history/countries/FRA - Fen.txt",
                "capital = 2 technology_group = belt primary_culture = fen",
            ),
            (
                "history/provinces/1 - Dawn.txt",
                "owner = FRA controller = FRA add_core = FRA culture = shore base_tax = 8 base_production = 6 base_manpower = 5",
            ),
            (
                "history/provinces/2 - Lark.txt",
                "owner = FRA controller = FRA add_core = FRA culture = peak base_tax = 8 base_production = 6 base_manpower = 5",
            ),
            (
                "history/provinces/3 - Gale.txt",
                "owner = FRA controller = FRA culture = fen base_tax = 8 base_production = 6 base_manpower = 5",
            ),
            (
                "decisions/local.txt",
                "country_decisions = { cede = { effect = { 1 = { cede_province = ENG } } } }",
            ),
        ],
    );
    let g = opening(&stack(&[extra])).unwrap();
    let d = g.start_date();
    let peace = g.into_world();
    let war = |a: &str, b: &str| {
        peace.clone().with_opening_wars(
            vec![OpeningWarSpec {
                started_on: d,
                casus_belli: CasusBelli::NoCb,
                attackers: vec![(a.into(), d)],
                defenders: vec![(b.into(), d)],
            }],
            vec![],
        )
    };
    let has = |w: &World, id| {
        w.province_unrest_breakdown(id, d)
            .unwrap()
            .entries
            .iter()
            .any(|m| {
                matches!(
                    m.source,
                    ModifierSource::LocalYield {
                        source: augustus_core::LocalYieldSource::NationalDefense
                    }
                )
            })
    };
    assert!(!has(&peace, 1));
    assert!(!has(&war("FRA", "ENG"), 1));
    let mut defense = war("ENG", "FRA");
    assert!(has(&defense, 1));
    assert!(!has(&defense, 2));
    assert!(!has(&defense, 3));
    assert_eq!(
        defense.province_unrest(1, d).unwrap(),
        peace.province_unrest(1, d).unwrap() - Money::from(4)
    );
    let mut ceded = defense.clone();
    enact(&mut ceded, d, "cede");
    assert!(!has(&ceded, 1));
    defense.make_peace("ENG", "FRA", &[], d).unwrap();
    assert!(!has(&defense, 1));
}

#[test]
fn faction_progress_treatment_rising_and_expiry() {
    let g = game(&format!(
        "{RATES}
        harsh_treatment = {{ local_unrest = -7 }}
        recent_uprising = {{ local_unrest = -12 picture = badge }}"
    ));
    let d = g.start_date();
    let mut sim = Simulation::new(d);
    let mut w = g.state().clone();
    enact(&mut w, d, "fund");
    enact(&mut w, d, "protest");
    sim.advance_days(&mut w, 141, Some("FRA"));
    let now = sim.clock().date();
    let (&id, f) = w
        .rebels()
        .factions
        .iter()
        .find(|(_, f)| f.provinces.contains(&1))
        .unwrap();
    assert_eq!(f.progress, 50000);
    let mut treated = w.clone();
    let cost = treated.quote_harsh_treatment("FRA", id).unwrap();
    let before = treated.country("FRA").unwrap().monarch_power.mil;
    let treatment = Command::HarshTreatment {
        country: "FRA".into(),
        faction_id: id,
    };
    treated.execute(treatment.clone(), now).unwrap();
    assert_eq!(treated.rebels().factions[&id].progress, 20000);
    assert_eq!(
        before - treated.country("FRA").unwrap().monarch_power.mil,
        cost
    );
    assert!(treated.execute(treatment, now).is_err());
    assert_eq!(treated.province_unrest(1, now), Some(Money::new(25, 1)));
    let mut natural = w.clone();
    let mut clock = sim.clone();
    clock.advance_days(&mut natural, 153, Some("FRA"));
    assert!(natural.rebels().has_army(id));
    assert_eq!(
        natural.province_unrest(1, clock.clock().date()),
        Some(Money::new(-95, 1))
    );
    for cmd in [
        Command::AcceptRebelDemands {
            country: "FRA".into(),
            faction_id: id,
        },
        Command::ProvokeRevolt {
            country: "FRA".into(),
            faction_id: id,
        },
    ] {
        let mut active = w.clone();
        active.execute(cmd, now).unwrap();
        assert_eq!(active.province_unrest(1, now), Some(Money::new(-95, 1)));
        assert_eq!(active.province_unrest(2, now), Some(Money::ZERO));
        assert_eq!(active.recruitment_terms(1, UnitKind::Infantry).1, 24);
        let mut saved = SavedGame::capture(&active, &sim, "FRA")
            .restore(g.state())
            .unwrap();
        let expiry = now.checked_add_months(2).unwrap();
        saved.simulation.advance_days(
            &mut saved.world,
            now.days_until(expiry) as u32 - 1,
            Some("FRA"),
        );
        assert_eq!(
            saved
                .world
                .province_unrest(1, saved.simulation.clock().date()),
            Some(Money::new(-95, 1))
        );
        saved
            .simulation
            .advance_days(&mut saved.world, 1, Some("FRA"));
        assert_eq!(
            saved.world.province_unrest(1, expiry),
            Some(Money::new(25, 1))
        );
        assert_eq!(saved.world.recruitment_terms(1, UnitKind::Infantry).1, 30);
    }
}

#[test]
fn absent_or_unresolved_uprising_does_not_attach_a_timer() {
    for rules in [
        "",
        "recent_uprising = { local_unrest = -6 } recent_uprising = { }",
        "recent_uprising = { local_unrest = -6 missing_effect = 1 }",
    ] {
        let g = game(rules);
        let d = g.start_date();
        let mut w = g.into_world();
        enact(&mut w, d, "protest");
        let mut sim = Simulation::new(d);
        sim.advance_days(&mut w, 141, Some("FRA"));
        let now = sim.clock().date();
        let (&id, _) = w
            .rebels()
            .factions
            .iter()
            .find(|(_, f)| f.provinces.contains(&1))
            .unwrap();
        w.execute(
            Command::ProvokeRevolt {
                country: "FRA".into(),
                faction_id: id,
            },
            now,
        )
        .unwrap();
        assert_eq!(w.province_unrest(1, now), Some(Money::new(25, 1)));
        assert!(
            !w.script_state().province_modifiers[&1]
                .iter()
                .any(|m| m.id == "recent_uprising")
        );
    }
}

#[test]
fn ai_orders_use_the_local_duration() {
    let g = game(RATES);
    let d = g.start_date();
    let mut w = g.into_world().with_opening_wars(
        vec![OpeningWarSpec {
            started_on: d,
            casus_belli: CasusBelli::NoCb,
            attackers: vec![("ENG".into(), d)],
            defenders: vec![("FRA".into(), d)],
        }],
        vec![],
    );
    enact(&mut w, d, "fund");
    enact(&mut w, d, "protest");
    let mut sim = Simulation::new(d);
    for _ in 0..40 {
        sim.advance_days_observe_with_events(&mut w, 1, None);
        if let Some(r) = w.recruitment(1) {
            assert_eq!(r.started_on.days_until(r.completes_on), 30);
            return;
        }
    }
    panic!("no order at the first eligible site");
}

#[test]
fn seat_and_checkpoint_reprice_development_on_the_same_day() {
    use augustus_core::{
        EventSink,
        lockstep::{Host, Proposal, Seat},
        sync::{SeatFrame, SeatSyncTarget},
    };
    let g = game("development_scaled = { local_development_cost = 0.04 }");
    let date = g.start_date();
    let mut w = g.state().clone();
    enact(&mut w, date, "fund");
    let mut sim = Simulation::new(date);
    let mut host = Host::new(
        &mut w,
        1,
        [(
            1,
            Seat {
                country: "FRA".into(),
                peer: Some(1),
            },
        )]
        .into(),
        false,
        8,
    )
    .unwrap();
    let frame = || SeatFrame {
        date,
        humans: &["FRA"],
        events: &[],
    };
    let sight = w.visibility_for(Some("FRA"));
    let (base, mut cursor) =
        w.extract_seat_baseline(SeatSyncTarget::Country("FRA".into()), &sight, frame());
    let mut view = g.state().clone();
    view.apply_authoritative_baseline(g.state(), &base).unwrap();
    assert_eq!(price(&view), 70);
    w.take_change_log();
    host.submit(
        1,
        Proposal {
            generation: 1,
            seat: 1,
            sequence: 1,
            command: grow(),
        },
    )
    .unwrap();
    let (_, report) = host
        .seal(
            &mut w,
            &mut sim,
            vec![],
            false,
            &mut EventSink::for_commit(),
        )
        .unwrap();
    assert!(report.receipts[0].result.is_ok());
    let delta = w.extract_seat_delta(&mut cursor, frame(), w.change_log(), None);
    view.apply_authoritative_patch(g.state(), &delta).unwrap();
    let (restored, _, _) = host
        .checkpoint(&w, &sim)
        .unwrap()
        .restore(g.state(), 8)
        .unwrap();
    for other in [&view, &restored, &w] {
        assert_eq!(price(other), 74);
        assert_eq!(
            other.country("FRA").unwrap().monarch_power,
            w.country("FRA").unwrap().monarch_power
        );
    }
}

#[test]
#[ignore = "requires EU4_GAME_DIR"]
fn installed_rates_charge_orders_and_a_month() {
    use augustus_core::{LocalYieldSource as S, ModifierKey as K};
    use augustus_eu4::assets::{
        dlc::{RulesPreset, assemble_rules},
        mods::ModCatalog,
    };
    let root = std::path::PathBuf::from(std::env::var_os("EU4_GAME_DIR").unwrap());
    let rules = assemble_rules(
        &root,
        &ModCatalog::default(),
        RulesPreset::Base1375Free.selection(),
    )
    .unwrap();
    let (extra,_files)=layer("local_order",&[
        ("common/event_modifiers/local_order.txt","district_strike = { local_unrest = 14.25 }"),
        ("decisions/local_order.txt","country_decisions = {
          district_fund = { ai_will_do = { factor = 0 } potential = { tag = FRA } effect = { add_dip_power = 300 add_treasury = 500 } }
          district_strike = { ai_will_do = { factor = 0 } potential = { tag = FRA } effect = { 200 = { add_province_modifier = { name = district_strike duration = 40 } } } }
        }")
    ]);
    let g = opening(&ContentStack::from_layers(
        [rules.stack.layers(), &[extra]].concat(),
    ))
    .unwrap();
    let d = g.start_date();
    let mut w = g.into_world();
    let r = &w.economy_rules().local_yields;
    for (source, key) in [
        (S::ProvincialProductionSize, K::ShipRecruitSpeed),
        (S::DevelopmentScaled, K::LocalDevelopmentCost),
        (S::Unrest, K::RegimentRecruitSpeed),
        (S::Unrest, K::ShipRecruitSpeed),
        (S::Unrest, K::LocalTaxModifier),
        (S::NationalDefense, K::LocalUnrest),
    ] {
        eprintln!("{source:?}.{key:?} {:?}", r[&source][&key]);
    }
    eprintln!(
        "uprising months {} {:?}",
        w.rebel_rules().recent_uprising_months,
        w.script_catalog().modifiers["recent_uprising"].values
    );
    assert!(w.rebel_rules().recent_uprising_months > 0);
    enact(&mut w, d, "district_fund");
    let dip = w.country("FRA").unwrap().monarch_power.dip;
    let quote = |w: &World| {
        w.quote_develop_province("FRA", 200, DevelopmentKind::Production)
            .unwrap()
    };
    let cost = quote(&w);
    let output = w.goods_output(200).unwrap().quantity;
    w.execute(
        Command::DevelopProvince {
            country: "FRA".into(),
            province: 200,
            kind: DevelopmentKind::Production,
        },
        d,
    )
    .unwrap();
    assert_eq!(dip - w.country("FRA").unwrap().monarch_power.dip, cost);
    eprintln!(
        "dev {cost} next {} goods {output} -> {}",
        quote(&w),
        w.goods_output(200).unwrap().quantity
    );
    let mut calm = w.clone();
    let before = w.province_annual_tax(200).unwrap();
    let infantry = UnitKind::Infantry;
    let light = ShipKind::Light;
    let reg = w.recruitment_terms(200, infantry).1;
    let ship = w.quote_ship("FRA", 200, light, d).unwrap().task;
    enact(&mut w, d, "district_strike");
    let unrest = w.province_unrest(200, d).unwrap();
    let after = w.province_annual_tax(200).unwrap();
    assert!(after < before);
    w.start_recruitment("FRA", 200, infantry, d).unwrap();
    w.execute(
        Command::BuildShip {
            country: "FRA".into(),
            province: 200,
            kind: light,
        },
        d,
    )
    .unwrap();
    let r = w.recruitment(200).unwrap();
    let s = &w.ship_queue(200)[0].task;
    let days = r.started_on.days_until(r.completes_on);
    let afloat = s.started_on.days_until(s.completes_on);
    let old = ship.started_on.days_until(ship.completes_on);
    eprintln!(
        "unrest {unrest} annual {before} -> {after}; army {reg} -> {days}; ship {old} -> {afloat}"
    );
    assert!(days > reg as i32 && afloat > old);
    let paid = |state: &mut World| {
        Simulation::new(d).advance_days(state, 20, None);
        state
            .country("FRA")
            .unwrap()
            .finances
            .last_settlement()
            .unwrap()
            .tax
    };
    let taxes = [paid(&mut calm), paid(&mut w)];
    eprintln!("monthly tax {taxes:?}");
    assert!(taxes[0] > taxes[1]);
}

#[test]
fn marching_ends_stationary_suppression_for_tax_and_orders() {
    let g = game(&format!(
        "{RATES}
        base_values = {{ global_unrest = 2.5 }}
        friendly_regiments = {{ local_unrest = -4 }}"
    ));
    let d = g.start_date();
    let mut w = g.into_world();
    let (&army_id, army) = w.armies().iter().find(|(_, a)| a.country == "FRA").unwrap();
    let id = army.province;
    let tax = w.province_annual_tax(id).unwrap();
    let days = w.recruitment_terms(id, UnitKind::Infantry).1;
    w.execute(
        Command::MoveArmy {
            country: "FRA".into(),
            army_id,
            destination: if id == 1 { 2 } else { 1 },
        },
        d,
    )
    .unwrap();
    assert!(w.province_annual_tax(id).unwrap() < tax);
    assert!(w.recruitment_terms(id, UnitKind::Infantry).1 > days);
    assert_eq!(w.province_unrest(id, d), Some(Money::new(25, 1)));
}

#[test]
fn policy_unrest_and_development_only_reprice_new_orders() {
    let g = game(RATES);
    let d = g.start_date();
    let mut w = port(g.into_world());
    enact(&mut w, d, "fund");
    enact(&mut w, d, "protest");
    enact(&mut w, d, "devolve");
    let cost = price(&w);
    let order = |w: &mut World| {
        w.start_recruitment("FRA", 1, UnitKind::Infantry, d)
            .unwrap();
        w.execute(
            Command::BuildShip {
                country: "FRA".into(),
                province: 1,
                kind: ShipKind::Light,
            },
            d,
        )
        .unwrap();
    };
    order(&mut w);
    let troop = w.recruitment_queue(1)[0].clone();
    let ship = w.ship_queue(1)[0].clone();
    linked_policy::set(&mut w, d, "district", true);
    assert_eq!(w.province_annual_tax(1), Some(Money::new(4512, 3)));
    assert_eq!(price(&w), cost - 10);
    order(&mut w);
    let next_troop = w.recruitment_queue(1)[1].clone();
    let next_ship = w.ship_queue(1)[1].clone();
    let duration = |r: &augustus_core::Recruitment| r.started_on.days_until(r.completes_on);
    assert_eq!((duration(&troop), duration(&next_troop)), (30, 28));
    let days = |r: &augustus_core::ShipOrder| r.task.started_on.days_until(r.task.completes_on);
    assert_eq!((days(&ship), days(&next_ship)), (113, 103));
    let dip = w.country("FRA").unwrap().monarch_power.dip;
    w.execute(grow(), d).unwrap();
    assert_eq!(dip - w.country("FRA").unwrap().monarch_power.dip, cost - 10);
    linked_policy::set(&mut w, d, "district", false);
    assert_eq!(w.province_annual_tax(1), Some(Money::new(432, 2)));
    assert_eq!(w.recruitment_queue(1), &[troop, next_troop]);
    assert_eq!(w.ship_queue(1), &[ship, next_ship]);
}
