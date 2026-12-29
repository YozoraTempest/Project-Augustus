// SPDX-License-Identifier: GPL-3.0-only

use augustus_core::{Command, Country, GameDate, ModifierKey, Money, REBEL_TAG, Simulation, World};
use augustus_eu4::{
    content::{ContentLayer, ContentStack, LayerKind, MountSource},
    world::OpeningWorld,
};

fn opening(files: &[(&str, &str)]) -> OpeningWorld {
    let overlay = tempfile::tempdir().unwrap();
    for (path, text) in files {
        let path = overlay.path().join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    let base = ContentStack::single_base(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/mini_eu4"
    ));
    let mut layers = base.layers().to_vec();
    layers.push(ContentLayer {
        id: "tax".into(),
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

fn flat(world: &World, tag: &str) -> Money {
    world
        .country_modifier_breakdown(tag, ModifierKey::GlobalTaxIncome)
        .unwrap()
        .flat_total
}

#[test]
fn effective_all_nations_block_applies_once_after_province_rates() {
    for (field, expected) in [
        ("global_tax_income = -3.75", Money::new(-375, 2)),
        ("global_tax_income = 0", Money::ZERO),
        ("", Money::ZERO),
    ] {
        let game = opening(&[
            (
                "common/static_modifiers/mini.txt",
                "base_values = { global_manpower = 10 global_tax_modifier = 0.5 } all_nations = { land_forcelimit = 6 global_tax_income = 40 } development = { land_forcelimit = 0.1 }",
            ),
            (
                "common/static_modifiers/z.txt",
                &format!("all_nations = {{ land_forcelimit = 8 {field} }}"),
            ),
        ]);
        let w = game.state();
        assert_eq!(flat(w, "FRA"), expected);
        assert_eq!(w.province_annual_tax(1), Some(Money::from(12)));
        assert_eq!(
            w.country_monthly_budget("FRA").unwrap().tax,
            (Money::from(36) + expected) / Money::from(12)
        );
    }
}

#[test]
fn subject_tax_ends_on_release_and_income_effect_uses_current_budget() {
    let game = opening(&[
        (
            "common/static_modifiers/z.txt",
            "base_values = { global_tax_income = 1 vassal_income = 0.2 } all_nations = { land_forcelimit = 6 global_tax_income = 7.5 } subject_nation = { global_tax_income = -4 }",
        ),
        (
            "common/subject_types/fees.txt",
            "default = { modifier_subject = { modifier = subject_nation } } vassal = { copy_from = default takes_diplo_slot = yes pays_overlord = 1 relative_power_class = 0 }",
        ),
        (
            "history/diplomacy/fees.txt",
            "vassal = { first = FRA second = ENG start_date = 1444.11.11 }",
        ),
        (
            "decisions/grant.txt",
            "country_decisions = { grant = { effect = { add_years_of_income = 0.35 } } }",
        ),
    ]);
    let date = game.start_date();
    let saved = augustus_core::SavedGame::capture(game.state(), &Simulation::new(date), "FRA");
    let mut w = saved.restore(game.state()).unwrap().world;
    assert_eq!(flat(&w, "FRA"), Money::new(85, 1));
    assert_eq!(flat(&w, "ENG"), Money::new(45, 1));
    let before = w.country("ENG").unwrap().finances.treasury();
    let budget = w.country_monthly_budget("ENG").unwrap();
    assert_eq!(budget.vassal_fee, budget.tax * Money::new(2, 1));
    assert_eq!(
        w.country_monthly_budget("FRA").unwrap().vassal_income,
        budget.vassal_fee
    );
    let mut settled = w.clone();
    Simulation::new(date).advance_days(&mut settled, 20, None);
    let bill = settled
        .country("ENG")
        .unwrap()
        .finances
        .last_settlement()
        .unwrap();
    assert_eq!(bill.vassal_fee, bill.tax * Money::new(2, 1));
    assert_eq!(
        settled
            .country("FRA")
            .unwrap()
            .finances
            .last_settlement()
            .unwrap()
            .vassal_income,
        bill.vassal_fee
    );
    w.execute(
        Command::EnactDecision {
            country: "ENG".into(),
            decision_id: "grant".into(),
        },
        date,
    )
    .unwrap();
    assert_eq!(
        w.country("ENG").unwrap().finances.treasury() - before,
        budget.total_income() * Money::new(42, 1)
    );
    w.execute(
        Command::ReleaseSubject {
            actor: "FRA".into(),
            target: "ENG".into(),
        },
        date,
    )
    .unwrap();
    assert_eq!(flat(&w, "ENG"), Money::new(85, 1));
    assert_eq!(
        w.country_monthly_budget("ENG").unwrap().tax,
        (Money::from(24) + Money::new(85, 1)) / Money::from(12)
    );
}

#[test]
fn monthly_settlement_carries_fractional_tax_through_the_year() {
    let game = opening(&[(
        "common/static_modifiers/z.txt",
        "all_nations = { land_forcelimit = 6 global_tax_income = 5.125 }",
    )]);
    let mut sim = Simulation::new(game.start_date());
    let mut w = game.state().clone();
    let mut total = Money::ZERO;
    let first = GameDate::new(1444, 12, 1).unwrap();
    for month in 0..12 {
        let due = first.checked_add_months(month).unwrap();
        let days = sim.clock().date().days_until(due) as u32;
        let forecast = w
            .forecast_country_monthly_budget("FRA", sim.clock().date())
            .unwrap();
        let before = w.country("FRA").unwrap().finances.treasury();
        sim.advance_days(&mut w, days, None);
        let finances = &w.country("FRA").unwrap().finances;
        let bill = finances.last_settlement().unwrap();
        assert_eq!(bill.settled_on, due);
        assert_eq!(bill.tax, forecast.tax);
        assert_eq!(finances.treasury() - before, bill.balance());
        total += bill.tax;
        if month == 5 {
            let restored = augustus_core::SavedGame::capture(&w, &sim, "FRA")
                .restore(game.state())
                .unwrap();
            w = restored.world;
            sim = restored.simulation;
        }
    }
    assert_eq!(total, Money::new(29125, 3));
}

#[test]
fn unlanded_countries_and_rebels_do_not_collect_the_national_tax() {
    let game = opening(&[(
        "common/static_modifiers/00_tax.txt",
        "all_nations = { global_tax_income = 9 }",
    )]);
    let base = game.state();
    let mut provinces = base.provinces().clone();
    provinces.retain(|id, _| matches!(id, 1 | 4));
    for p in provinces
        .values_mut()
        .filter(|p| p.owner.as_deref() == Some("ENG"))
    {
        p.owner = Some(REBEL_TAG.into());
        p.controller = p.owner.clone();
    }
    let world = World::new(
        ["FRA", "ENG", REBEL_TAG].map(Country::new),
        provinces,
        [1, 4],
        [],
        base.military_rules().clone(),
        [],
    )
    .unwrap()
    .with_economy_rules(base.economy_rules().clone());
    assert_eq!(flat(&world, "FRA"), Money::from(9));
    assert_eq!(flat(&world, "ENG"), Money::ZERO);
    assert_eq!(flat(&world, REBEL_TAG), Money::ZERO);
}

#[test]
fn subject_type_inheritance_controls_the_monthly_tax_penalty() {
    let game = opening(&[
        ("common/static_modifiers/z.txt", "all_nations = { land_forcelimit = 6 global_tax_income = 9 } subject_nation = { global_tax_income = -3 }"),
        ("common/subject_types/dues.txt", "
            default = { modifier_subject = { modifier = subject_nation } }
            vassal = { copy_from = default }
            tributary_state = { copy_from = default modifier_subject = clear can_send_tribute = yes }
            exempt = { copy_from = vassal modifier_subject = clear }
            restored = { copy_from = tributary_state modifier_subject = { modifier = subject_nation } }
        "),
    ]);
    for (id, tax) in [
        ("vassal", 2500),
        ("tributary_state", 2750),
        ("exempt", 2750),
        ("restored", 2500),
    ] {
        let mut ties = game.state().diplomacy().clone();
        if id == "tributary_state" {
            assert!(ties.add_opening_tributary("FRA", "ENG"));
        } else {
            ties.add_subject_type_since(
                "FRA",
                "ENG",
                &game.state().diplomacy_rules().subject_types[id],
                Some(game.start_date()),
            );
        }
        let mut w = game.state().clone().with_diplomacy(ties);
        assert_eq!(w.subject_rules("ENG").unwrap().type_id, id);
        let mut sim = Simulation::new(game.start_date());
        sim.advance_days(&mut w, 20, None);
        assert_eq!(
            w.country("ENG")
                .unwrap()
                .finances
                .last_settlement()
                .unwrap()
                .tax,
            Money::new(tax, 3),
            "{id}"
        );
    }
}

#[test]
fn occupied_tax_follows_capture_and_recovery_through_monthly_settlement() {
    let game = opening(&[
        (
            "common/static_modifiers/z.txt",
            "war_exhaustion = { global_unrest = 1.25 local_tax_modifier = -1 }
             occupied = { local_tax_modifier = -0.375 global_unrest = 9 trade_goods_size_modifier = -1 local_monthly_devastation = 0.25 } under_siege = { local_monthly_devastation = 0.125 } all_nations = { land_forcelimit = 6 global_tax_income = 5.125 }",
        ),
        (
            "decisions/border.txt",
            "country_decisions = {
                levy = { effect = { add_years_of_income = 1 } }
                strain = { effect = { add_war_exhaustion = 2 } }
                fatigue = { effect = { add_war_exhaustion = 5 } }
            }",
        ),
    ]);
    let date = game.start_date();
    let mut w = game.state().clone();
    let mut sim = Simulation::new(date);
    let army = |w: &World, tag: &str| w.armies().values().find(|a| a.country == tag).unwrap().id();
    let eng = army(&w, "ENG");
    let fra = army(&w, "FRA");
    w.declare_war("ENG", "FRA", date).unwrap();
    // 安排行军使占领恰好发生在月初，当天月账先于控制权转移。
    let due = GameDate::new(1445, 2, 1).unwrap();
    let march = w
        .quote_movement("ENG", eng, 3, date)
        .unwrap()
        .days_remaining(date);
    let duration = march + augustus_core::OCCUPATION_PHASE_DAYS - 1;
    sim.advance_days(&mut w, date.days_until(due) as u32 - duration, None);
    w.move_army("ENG", eng, 3, sim.clock().date()).unwrap();
    sim.advance_days(&mut w, duration - 1, None);
    let tax = |w: &World| w.province_annual_tax(3).unwrap();
    assert!(w.province(3).unwrap().occupation.is_some());
    let eve = sim.clock().date();
    let unrest = w.province_unrest(3, eve).unwrap();
    for (country, decision_id) in [("FRA", "strain"), ("ENG", "fatigue")] {
        w.execute(
            Command::EnactDecision {
                country: country.into(),
                decision_id: decision_id.into(),
            },
            eve,
        )
        .unwrap();
        assert_eq!(
            w.province_unrest(3, eve).unwrap(),
            unrest + Money::new(25, 1)
        );
    }
    assert_eq!(w.country("ENG").unwrap().war_exhaustion_milli, 5000);
    let check_sources = |w: &World, date, occupied: bool| {
        use augustus_core::{ModifierScope, ModifierSource, ModifierValue};
        let unrest = w.province_unrest_breakdown(3, date).unwrap();
        let local = w
            .province_modifier_breakdown(3, ModifierKey::LocalTaxModifier)
            .unwrap();
        let contributions = |entries: &[augustus_core::ModifierEntry]| {
            entries
                .iter()
                .filter(|e| {
                    matches!(
                        e.source,
                        ModifierSource::WarExhaustion | ModifierSource::Occupied
                    )
                })
                .map(|e| (e.source.clone(), e.scope, e.value))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            contributions(&unrest.entries),
            [(
                ModifierSource::WarExhaustion,
                ModifierScope::Country,
                ModifierValue::Flat(Money::new(25, 1))
            )]
        );
        assert_eq!(
            contributions(&local.entries),
            occupied
                .then_some((
                    ModifierSource::Occupied,
                    ModifierScope::Province,
                    ModifierValue::Permille(-375)
                ))
                .into_iter()
                .collect::<Vec<_>>()
        );
    };
    check_sources(&w, eve, false);
    assert_eq!(tax(&w), Money::from(8));
    let prior = w
        .forecast_country_monthly_budget("ENG", sim.clock().date())
        .unwrap();
    w.take_change_log();
    sim.advance_days(&mut w, 1, None);
    let settled = w
        .country("ENG")
        .unwrap()
        .finances
        .last_settlement()
        .unwrap();
    assert_eq!(settled.settled_on, due);
    assert_eq!(settled.tax, prior.tax);
    assert!(w.change_log().map_control_provinces.contains(&3));
    assert_eq!(w.province(3).unwrap().controller.as_deref(), Some("ENG"));
    assert_eq!(tax(&w), Money::from(5));
    check_sources(&w, due, true);
    assert_eq!(
        w.country_monthly_budget("ENG").unwrap().tax,
        Money::new(34125, 3) / Money::from(12)
    );
    assert_eq!(
        w.country_monthly_budget("FRA").unwrap().tax,
        Money::new(21125, 3) / Money::from(12)
    );
    assert_eq!(w.province_devastation(3), Some(Money::new(125, 3)));
    let mut decision = w.clone();
    let cash = decision.country("ENG").unwrap().finances.treasury();
    decision
        .execute(
            Command::EnactDecision {
                country: "ENG".into(),
                decision_id: "levy".into(),
            },
            due,
        )
        .unwrap();
    assert_eq!(
        decision.country("ENG").unwrap().finances.treasury() - cash,
        w.country_monthly_budget("ENG").unwrap().total_income() * Money::from(12)
    );
    use augustus_core::sync::{SeatFrame, SeatSyncTarget};
    for tag in ["ENG", "FRA"] {
        let now = sim.clock().date();
        let (seat, _) = w.extract_seat_baseline(
            SeatSyncTarget::Country(tag.into()),
            &[2; 7],
            SeatFrame {
                date: now,
                humans: &["ENG", "FRA"],
                events: &[],
            },
        );
        assert_eq!(
            seat.initial.budget,
            w.forecast_country_monthly_budget(tag, now)
        );
    }
    let restored = augustus_core::SavedGame::capture(&w, &sim, "ENG")
        .restore(game.state())
        .unwrap();
    let mut loaded = restored.world;
    let mut clock = restored.simulation;
    let before = w.country("ENG").unwrap().finances.treasury();
    let forecast = w
        .forecast_country_monthly_budget("ENG", sim.clock().date())
        .unwrap();
    let days = due.days_until(due.checked_add_months(1).unwrap()) as u32;
    sim.advance_days(&mut w, days, None);
    clock.advance_days(&mut loaded, days, None);
    let finances = &w.country("ENG").unwrap().finances;
    let bill = finances.last_settlement().unwrap();
    assert_eq!(bill.tax, forecast.tax);
    assert_eq!(finances.treasury() - before, bill.balance());
    assert_eq!(finances, &loaded.country("ENG").unwrap().finances);
    check_sources(&loaded, clock.clock().date(), true);
    assert_eq!(w.province_devastation(3), Some(Money::new(375, 3)));
    let now = sim.clock().date();
    w.move_army("ENG", eng, 5, now).unwrap();
    sim.advance_days(&mut w, 30, None);
    w.move_army("FRA", fra, 3, sim.clock().date()).unwrap();
    sim.advance_days(&mut w, 90, None);
    assert_eq!(w.province(3).unwrap().controller.as_deref(), Some("FRA"));
    assert_eq!(tax(&w), Money::from(8));
    check_sources(&w, sim.clock().date(), false);
    for (_, tax) in w.monthly_taxes(["FRA", "ENG"]) {
        assert_eq!(tax, Money::new(29125, 3) / Money::from(12));
    }
}
