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
            "base_values = { global_tax_income = 1 } all_nations = { land_forcelimit = 6 global_tax_income = 7.5 } subject_nation = { global_tax_income = -4 }",
        ),
        (
            "common/subject_types/fees.txt",
            "default = { modifier_subject = { modifier = subject_nation } } vassal = { copy_from = default takes_diplo_slot = yes }",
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
fn capacity_bases_do_not_reenter_country_modifiers() {
    let game = opening(&[
        (
            "common/static_modifiers/z.txt",
            "base_values = { missionaries = 3 num_of_parliament_issues = 7 }",
        ),
        (
            "common/parliament_issues/a.txt",
            "river = { category = 2 allow = {} backing_percentage = 0 }",
        ),
    ]);
    let world = game.state();
    assert_eq!(world.religion_rules().base_missionaries, 3);
    assert_eq!(
        world.script_catalog().parliament_rules.params.issue_base,
        Some(7)
    );
    let totals = [
        ModifierKey::Missionaries,
        ModifierKey::NumOfParliamentIssues,
    ]
    .map(|key| {
        world
            .country_modifier_breakdown("FRA", key)
            .unwrap()
            .flat_total
    });
    assert_eq!(totals, [Money::ZERO; 2]);
}
