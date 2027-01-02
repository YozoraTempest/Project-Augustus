// SPDX-License-Identifier: GPL-3.0-only

use augustus_core::{Command, Country, GameDate, ModifierKey, Money, REBEL_TAG, Simulation, World};
use augustus_eu4::{
    content::{ContentLayer, ContentStack, LayerKind, MountSource},
    world::OpeningWorld,
};

fn opening(files: &[(&str, &str)]) -> OpeningWorld {
    layered_opening(files, "tax", LayerKind::Mod)
}

fn layered_opening(files: &[(&str, &str)], id: &str, kind: LayerKind) -> OpeningWorld {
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
        id: id.into(),
        kind,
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
            "war_exhaustion = { manpower_recovery_speed = -0.02 sailors_recovery_speed = -0.04 global_unrest = 1.25 global_trade_goods_size_modifier = -0.02 local_tax_modifier = -1 }
             occupied = { local_manpower_modifier = -0.5 local_sailors_modifier = -0.5 province_trade_power_modifier = -0.4 local_tax_modifier = -0.375 global_unrest = 9 trade_goods_size_modifier = -0.375 local_monthly_devastation = 0.25 } under_siege = { province_trade_power_modifier = -0.15 trade_goods_size_modifier = -0.125 local_monthly_devastation = 0.125 } devastation = { local_manpower_modifier = -1 local_sailors_modifier = -2 trade_goods_size_modifier = -0.8 } all_nations = { land_forcelimit = 6 global_tax_income = 5.125 }",
        ),
        (
            "common/tradenodes/border.txt",
            "bay = { location = 3 members = { 1 2 3 4 5 6 } }",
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
    let initial = game
        .into_world()
        .with_naval_rules(augustus_core::NavalRules {
            ports: [(3, 5)].into(),
            sailors_per_development: 100,
            recovery_months: 10,
            ..Default::default()
        });
    let mut w = initial.clone();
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
        for key in [
            ModifierKey::LocalManpowerModifier,
            ModifierKey::LocalSailorsModifier,
        ] {
            let entries = w.province_modifier_breakdown(3, key).unwrap().entries;
            assert_eq!(
                entries
                    .iter()
                    .filter(|e| e.source == ModifierSource::Occupied)
                    .count(),
                usize::from(occupied)
            );
            assert_eq!(
                entries
                    .iter()
                    .filter(|e| e.source == ModifierSource::Devastation)
                    .count(),
                usize::from(w.province_devastation(3).unwrap() > Money::ZERO)
            );
        }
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
    let goods = |w: &World, rate: i64| {
        let quantity = Money::new(12, 1) * Money::new(1000 + rate, 3);
        assert_eq!(
            w.province_goods_output(3),
            Some((quantity, quantity * Money::TWO))
        );
        assert_eq!(w.province_annual_production(3), Some(quantity * Money::TWO));
        assert_eq!(
            w.province_modifier_breakdown(3, ModifierKey::GoodsProducedModifier)
                .unwrap()
                .permille_total,
            rate
        );
    };
    let power = |w: &World, expected| {
        let input = w.province_trade_power(3).unwrap();
        assert_eq!(input.local_permille, expected);
        let projection = w.trade_projection();
        let node = &projection.nodes["bay"];
        assert!(node.powers["ENG"] > Money::ZERO && node.powers["FRA"] > Money::ZERO);
        for tag in ["FRA", "ENG"] {
            assert_eq!(
                projection.income[tag],
                w.country_monthly_budget(tag).unwrap().trade
            );
        }
        // 在相同的控制、产量与税率下逐项移除贸易力来源，节点价值不应跟着变化。
        for siege in [false, true] {
            let mut rules = w.economy_rules().clone();
            let amount = if siege {
                rules.siege_trade_power_permille = None;
                if w.province(3).unwrap().under_siege() {
                    150
                } else {
                    0
                }
            } else {
                rules
                    .occupied_modifiers
                    .remove(&ModifierKey::ProvinceTradePowerModifier);
                if w.province(3).unwrap().controller.as_deref() == Some("ENG") {
                    400
                } else {
                    0
                }
            };
            let control = w.clone().with_economy_rules(rules);
            assert_eq!(
                control.province_trade_power(3).unwrap().local_permille,
                expected + amount
            );
            assert_eq!(tax(&control), tax(w));
            assert_eq!(control.province_goods_output(3), w.province_goods_output(3));
            let other = control.trade_projection();
            let market = &other.nodes["bay"];
            assert_eq!(node.local, market.local);
            assert_eq!(node.powers["ENG"], market.powers["ENG"]);
            assert_eq!(node.powers["FRA"] < market.powers["FRA"], amount > 0);
            assert_eq!(projection.income["FRA"] < other.income["FRA"], amount > 0);
            assert_eq!(projection.income["ENG"] > other.income["ENG"], amount > 0);
        }
    };
    assert_eq!(w.sailors("FRA"), (1900, 1900));
    assert_eq!(w.province_manpower(3), Some(1500));
    goods(&w, -165);
    power(&w, -150);
    check_sources(&w, eve, false);
    assert_eq!(tax(&w), Money::from(8));
    let cash = w.country("ENG").unwrap().finances.treasury();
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
    assert_eq!(
        w.country("ENG").unwrap().finances.treasury() - cash,
        settled.balance()
    );
    assert_eq!(settled.tax, prior.tax);
    assert_eq!(settled.production, prior.production);
    assert_eq!(settled.trade, prior.trade);
    assert_eq!(w.sailors("FRA"), (946, 946));
    assert_eq!(w.province_manpower(3), Some(748));
    assert_eq!(w.country_manpower("FRA").unwrap().available, 16500);
    goods(&w, -416);
    power(&w, -400);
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
        // 双方均看得见该省，只有省主能读取荒废原值。
        assert_eq!(
            seat.initial
                .extensions()
                .and_then(|e| e.devastation_units.get(&3))
                .copied(),
            (tag == "FRA").then_some(Some(Money::new(15, 1)))
        );
        assert_eq!(
            seat.initial.budget,
            w.forecast_country_monthly_budget(tag, now)
        );
    }
    let restored = augustus_core::SavedGame::capture(&w, &sim, "ENG")
        .restore(&initial)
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
    assert_eq!(bill.production, forecast.production);
    assert_eq!(bill.trade, forecast.trade);
    assert_eq!(loaded.sailors("FRA"), w.sailors("FRA"));
    assert_eq!(loaded.country_manpower("FRA"), w.country_manpower("FRA"));
    goods(&loaded, -418);
    goods(&w, -418);
    power(&loaded, -400);
    power(&w, -400);
    check_sources(&loaded, clock.clock().date(), true);
    assert_eq!(w.province_devastation(3), Some(Money::new(375, 3)));
    let now = sim.clock().date();
    w.move_army("ENG", eng, 5, now).unwrap();
    sim.advance_days(&mut w, 30, None);
    w.move_army("FRA", fra, 3, sim.clock().date()).unwrap();
    let mut recapturing = false;
    for _ in 0..90 {
        let before = w.sailors("FRA");
        let captured = w.province(3).unwrap().controller.as_deref() == Some("ENG");
        sim.advance_days(&mut w, 1, None);
        if captured && w.province(3).unwrap().controller.as_deref() == Some("FRA") {
            let after = w.sailors("FRA");
            assert!(after.1 > before.1);
            assert_eq!(after.0, before.0);
        }
        if w.province(3).unwrap().occupation.is_some() {
            let detail = w
                .province_modifier_breakdown(3, ModifierKey::GoodsProducedModifier)
                .unwrap();
            for source in [
                augustus_core::ModifierSource::UnderSiege,
                augustus_core::ModifierSource::Occupied,
                augustus_core::ModifierSource::Devastation,
            ] {
                assert_eq!(
                    detail.entries.iter().filter(|e| e.source == source).count(),
                    1
                );
            }
            if !recapturing {
                power(&w, -550);
            }
            recapturing = true;
        }
    }
    assert!(recapturing);
    power(&w, 0);
    assert!(
        !w.province_modifier_breakdown(3, ModifierKey::GoodsProducedModifier)
            .unwrap()
            .entries
            .iter()
            .any(|e| matches!(
                e.source,
                augustus_core::ModifierSource::Occupied | augustus_core::ModifierSource::UnderSiege
            ))
    );
    assert_eq!(w.province(3).unwrap().controller.as_deref(), Some("FRA"));
    assert_eq!(tax(&w), Money::from(8));
    check_sources(&w, sim.clock().date(), false);
    for (_, tax) in w.monthly_taxes(["FRA", "ENG"]) {
        assert_eq!(tax, Money::new(29125, 3) / Money::from(12));
    }
}

#[test]
fn monthly_goods_bill_uses_recovered_land_once_with_the_opening_remainder() {
    let game = opening(&[
        (
            "common/defines/land.lua",
            "NDefines.NMilitary.CONTROL_DEVASTATION_IMPACT = -60",
        ),
        (
            "common/static_modifiers/land.txt",
            "devastation = { trade_goods_size_modifier = -1.333 }",
        ),
        (
            "decisions/land.txt",
            "country_decisions = {
            damage = { effect = { 3 = { add_devastation = 25 } } }
            repair = { effect = { 3 = { add_devastation = -5 } } }
        }",
        ),
        (
            "common/tradenodes/river.txt",
            "river = { location = 2 members = { 1 2 3 } }",
        ),
    ]);
    let date = game.start_date();
    let mut sim = Simulation::new(date);
    let mut w = game.state().clone();
    let enact = |world: &mut World, id: &str, now| {
        world
            .execute(
                Command::EnactDecision {
                    country: "FRA".into(),
                    decision_id: id.into(),
                },
                now,
            )
            .unwrap()
    };
    enact(&mut w, "damage", date);
    let cash = |world: &World| world.country("FRA").unwrap().finances.treasury();
    // 生产分项按千分之一入账。三期未截断金额分别为 0.5466、0.5600、0.5734。
    for (year, month, after, paid, next) in [
        (1444, 12, 20, 546, 560),
        (1445, 1, 15, 560, 574),
        (1445, 2, 10, 574, 586),
    ] {
        let due = GameDate::new(year, month, 1).unwrap();
        let days = sim.clock().date().days_until(due) as u32;
        sim.advance_days(&mut w, days - 1, None);
        let eve = sim.clock().date();
        let before = cash(&w);
        let saved = augustus_core::SavedGame::capture(&w, &sim, "FRA");
        let mut replay = saved.restore(game.state()).unwrap();
        // 同一个前夜分叉。对照组提前手工恢复五点，关闭自动恢复，保留相同的国库和生产余量。
        let mut rules = w.script_catalog().clone();
        rules.land_rules.control_yearly = None;
        let mut reference = w.clone().with_script_catalog(rules);
        enact(&mut reference, "repair", eve);
        let current = w.province_goods_output(3).unwrap();
        let opening_trade = w.trade_projection().income["FRA"];
        let recovered = reference.province_goods_output(3).unwrap();
        assert!(recovered.0 > current.0);
        let expected = reference
            .forecast_country_monthly_budget("FRA", eve)
            .unwrap();
        let forecast = w.forecast_country_monthly_budget("FRA", eve).unwrap();
        assert_eq!(
            w.forecast_country_monthly_budget("FRA", eve),
            Some(forecast.clone())
        );
        assert_eq!(w.province_goods_output(3), Some(current));
        assert_eq!(cash(&w), before);
        let mut clock = sim.clone();
        clock.advance_days(&mut reference, 1, None);
        sim.advance_days(&mut w, 1, None);
        replay.simulation.advance_days(&mut replay.world, 1, None);
        let finances = &w.country("FRA").unwrap().finances;
        let bill = finances.last_settlement().unwrap();
        assert_eq!(w.province_devastation(3), Some(Money::from(after)));
        assert_eq!(w.province_goods_output(3), Some(recovered));
        assert_eq!(bill.production, expected.production);
        assert_eq!(bill.production, Money::new(paid, 3));
        assert_eq!(
            w.forecast_country_monthly_budget("FRA", due)
                .unwrap()
                .production,
            Money::new(next, 3)
        );
        assert_eq!(bill.trade, forecast.trade);
        assert_ne!(bill.trade, expected.trade);
        assert_eq!(bill.tax, expected.tax);
        assert_eq!(forecast.production, bill.production);
        assert_eq!(forecast.trade, opening_trade);
        assert_eq!(cash(&w) - before, bill.balance());
        assert_eq!(cash(&w) - cash(&reference), bill.trade - expected.trade);
        assert_eq!(finances, &replay.world.country("FRA").unwrap().finances);
    }
}

#[test]
fn damaged_full_state_loses_production_bonus_before_trade_and_credits_it_only_once() {
    use augustus_core::SavedGame;
    let game = layered_opening(
        &[
            ("map/area.txt", "delta = { 1 2 3 } coast = { 4 5 6 }"),
            (
                "common/tradenodes/river.txt",
                "river = { location = 2 members = { 1 2 3 } }",
            ),
            (
                "common/static_modifiers/land.txt",
                "prosperity = { trade_goods_size_modifier = 0.25 } devastation = { trade_goods_size_modifier = -2 }",
            ),
            (
                "common/defines/land.lua",
                "NDefines.NCountry.PROSPERITY_MONTHLY_DECLINE = -2",
            ),
            (
                "decisions/land.txt",
                "country_decisions = { damage = { effect = { 3 = { add_devastation = 25 } } } }",
            ),
        ],
        "Mandate of Heaven",
        LayerKind::Dlc,
    );
    let opening = game.state().clone();
    let start = game.start_date();
    let mut initial = opening.clone();
    let mut sim = Simulation::new(start);
    initial
        .execute(
            Command::EnactDecision {
                country: "FRA".into(),
                decision_id: "damage".into(),
            },
            start,
        )
        .unwrap();
    sim.advance_days(&mut initial, 19, None);
    let mut save = serde_json::to_value(SavedGame::capture(&initial, &sim, "FRA")).unwrap();
    let mut control = serde_json::from_value::<SavedGame>(save.clone())
        .unwrap()
        .restore(&opening)
        .unwrap();
    assert_eq!(control.world.province_prosperity(3), Some(Money::ZERO));
    save["land_conditions"]["states"]["FRA"]["delta"] = serde_json::json!("100");
    let mut full = serde_json::from_value::<SavedGame>(save)
        .unwrap()
        .restore(&opening)
        .unwrap();
    let cash = |w: &World| w.country("FRA").unwrap().finances.treasury();
    let forecast = |w: &World, date| w.forecast_country_monthly_budget("FRA", date).unwrap();
    let mut gap = Money::ZERO;
    for (n, progress) in [(1, 98), (31, 96)] {
        let now = full.simulation.clock().date();
        let a = forecast(&full.world, now);
        let b = forecast(&control.world, now);
        assert_eq!(a.production, b.production);
        assert_eq!(a.production, Money::new(5, 1));
        if n == 1 {
            assert!(
                full.world.province_annual_production(2)
                    > control.world.province_annual_production(2)
            );
            assert!(a.trade > b.trade);
            gap = a.trade - b.trade;
        } else {
            assert_eq!(a.trade, b.trade);
        }
        for (branch, quote) in [(&mut full, a), (&mut control, b)] {
            let before = cash(&branch.world);
            let missions = branch.world.forecast_with_merchants("FRA", now).unwrap().0;
            assert_eq!(missions, quote);
            branch.simulation.advance_days(&mut branch.world, n, None);
            let bill = branch
                .world
                .country("FRA")
                .unwrap()
                .finances
                .last_settlement()
                .unwrap();
            assert_eq!(bill.production, quote.production);
            assert_eq!(bill.trade, quote.trade);
            assert_eq!(cash(&branch.world) - before, bill.balance());
        }
        assert_eq!(
            full.world.province_prosperity(3),
            Some(Money::from(progress))
        );
        assert_eq!(
            full.world.province_goods_output(2),
            control.world.province_goods_output(2)
        );
        assert_eq!(cash(&full.world) - cash(&control.world), gap);
        if n == 1 {
            full = SavedGame::capture(&full.world, &full.simulation, "FRA")
                .restore(&opening)
                .unwrap();
        }
    }
}

#[test]
#[ignore = "requires EU4_GAME_DIR (1.37.5)"]
fn real_war_goods_reach_production_and_trade_bills() {
    use augustus_eu4::assets::{
        dlc::{RulesPreset, assemble_rules},
        mods::ModCatalog,
    };
    let root = std::path::PathBuf::from(std::env::var_os("EU4_GAME_DIR").unwrap());
    let mounted = assemble_rules(
        &root,
        &ModCatalog::default(),
        RulesPreset::Base1375Free.selection(),
    )
    .unwrap();
    let opening = mounted.opening(None, None, None).unwrap();
    let date = opening.start_date();
    let base = opening.state();
    let mut sim = Simulation::new(date);
    // 使用开局已有的边境部队，选择可在首个月结前抵达的无堡产地。
    let (mut w, id, owner, attacker) = base
        .armies()
        .values()
        .find_map(|a| {
            let tag = &a.country;
            base.land_neighbors(a.province)?.keys().find_map(|&id| {
                let owner = base.province(id)?.owner.as_deref()?;
                if owner == tag
                    || base.province_is_fortified(id)
                    || base.province_annual_production(id)? <= Money::ZERO
                    || base.armies().values().any(|army| army.province == id)
                    || base.trade_graph().province_node(id)? != base.main_trade_node(owner)?
                    || base.check_player_declaration(tag, owner).is_err()
                {
                    return None;
                }
                let mut w = base.clone();
                w.declare_war(tag, owner, date).ok()?;
                if w.quote_movement(tag, a.id(), id, date)
                    .ok()?
                    .days_remaining(date)
                    > 18
                {
                    return None;
                }
                w.move_army(tag, a.id(), id, date).ok()?;
                Some((w, id, owner, tag))
            })
        })
        .expect("reachable border province");
    sim.advance_days(&mut w, 19, None);
    assert!(w.province(id).unwrap().occupation.is_some());
    let node = base.trade_graph().province_node(id).unwrap();
    let mut rules = w.economy_rules().clone();
    assert!(rules.siege_goods_permille.take().is_some());
    let mut without = w.clone().with_economy_rules(rules);
    let mut replay = sim.clone();
    let mut power_rules = w.economy_rules().clone();
    assert!(power_rules.siege_trade_power_permille.take().is_some());
    let mut without_power = w.clone().with_economy_rules(power_rules);
    let mut power_replay = sim.clone();
    let sample = |w: &World| {
        let budget = w
            .forecast_country_monthly_budget(owner, sim.clock().date())
            .unwrap();
        let projection = w.trade_projection();
        assert_eq!(budget.trade, projection.income[owner]);
        let result = (
            w.goods_output(id).unwrap().quantity,
            w.province_annual_production(id).unwrap(),
            projection.nodes[node].local,
            budget.production,
            budget.trade,
        );
        eprintln!(
            "{attacker} → {owner} province {id} node {node} goods, annual production, node, production and trade bills {result:?}"
        );
        result
    };
    let on = sample(&w);
    let off = sample(&without);
    let no_power = sample(&without_power);
    assert_eq!(
        (on.0, on.1, on.2, on.3),
        (no_power.0, no_power.1, no_power.2, no_power.3)
    );
    let power = |world: &World| {
        let projection = world.trade_projection();
        let powers = &projection.nodes[node].powers;
        assert!(powers.len() > 1);
        let share = powers[owner] / powers.values().copied().sum::<Money>();
        (
            world.province_trade_power(id).unwrap().after_mercantilism,
            share,
        )
    };
    let (province, share) = power(&w);
    let (full, full_share) = power(&without_power);
    assert!(province < full && share < full_share && on.4 < no_power.4);
    assert!(on.0 < off.0 && on.1 < off.1 && on.2 < off.2 && on.3 < off.3 && on.4 < off.4);
    for (world, clock, expected) in [
        (&mut w, &mut sim, on),
        (&mut without, &mut replay, off),
        (&mut without_power, &mut power_replay, no_power),
    ] {
        clock.advance_days(world, 1, None);
        let bill = world
            .country(owner)
            .unwrap()
            .finances
            .last_settlement()
            .unwrap();
        assert_eq!((bill.production, bill.trade), (expected.3, expected.4));
    }
}

#[test]
fn exhaustion_reprices_income_inside_decisions_and_before_the_next_ai_choice() {
    let game = opening(&[
        ("common/tradenodes/river.txt", "river = { location = 2 members = { 1 2 3 4 5 6 } }"),
        ("common/static_modifiers/cost.txt", "war_exhaustion = { global_trade_goods_size_modifier = -0.1 manpower_recovery_speed = -0.02 sailors_recovery_speed = -0.04 global_unrest = 1 } devastation = { local_manpower_modifier = -1 }"),
        ("decisions/cost.txt", "country_decisions = {
            a_cancel = { potential = { tag = FRA } allow = { monthly_income = 3 }
                effect = { 3 = { add_devastation = 25 } add_war_exhaustion = 7 add_years_of_income = 1 change_tag = ENG } ai_will_do = { factor = 0 } }
            b_levy = { potential = { tag = FRA } allow = { monthly_income = 3 }
                effect = { add_war_exhaustion = 5 add_years_of_income = 1
                    if = { limit = { monthly_income = 3 } add_treasury = 100 }
                } ai_will_do = { factor = 1 } }
            c_relief = { potential = { tag = FRA } allow = { NOT = { monthly_income = 3 } }
                effect = { add_adm_power = 1 } ai_will_do = { factor = 1 } }
        }"),
    ]);
    let date = game.start_date();
    let mut w = game.state().clone();
    let cash = |w: &World| w.country("FRA").unwrap().finances.treasury();
    let income = |w: &World| w.country_monthly_budget("FRA").unwrap().total_income();
    let enact = |w: &mut World, id: &str| {
        w.execute(
            Command::EnactDecision {
                country: "FRA".into(),
                decision_id: id.into(),
            },
            date,
        )
    };
    let before = cash(&w);
    let base = w.trade_projection();
    assert!(income(&w) >= Money::from(3));
    let initial = w.country_manpower("FRA");
    w.take_change_log();
    assert!(enact(&mut w, "a_cancel").is_err());
    assert!(w.change_log().domains.is_empty());
    assert_eq!(w.country_manpower("FRA"), initial);
    assert_eq!(income(&w), income(game.state()));
    assert_eq!(cash(&w), before);
    assert_eq!(w.trade_projection().nodes, base.nodes);
    assert_eq!(w.country("FRA").unwrap().war_exhaustion_milli, 0);
    enact(&mut w, "b_levy").unwrap();
    use augustus_core::{DirtyDomains as D, ModifierSource, ModifierValue};
    assert!(w.change_log().domains.contains(
        D::MANPOWER
            | D::MILITARY
            | D::TRADE
            | D::TREASURY
            | D::PROVINCE_ECO
            | D::REBELS
            | D::MODIFIERS
            | D::SCRIPT
    ));
    for (key, value) in [
        (ModifierKey::ManpowerRecoverySpeed, -100),
        (ModifierKey::SailorsRecoverySpeed, -200),
        (ModifierKey::GoodsProducedModifier, -500),
    ] {
        let detail = w.country_modifier_breakdown("FRA", key).unwrap();
        assert_eq!(
            detail
                .entries
                .iter()
                .filter(|e| e.source == ModifierSource::WarExhaustion)
                .map(|e| e.value)
                .collect::<Vec<_>>(),
            [ModifierValue::Permille(value)]
        );
    }
    let now = w.trade_projection();
    assert_eq!(base.nodes["river"].powers, now.nodes["river"].powers);
    assert!(now.nodes["river"].local < base.nodes["river"].local);
    assert!(now.income["ENG"] < base.income["ENG"]);
    assert!(income(&w) < Money::from(3));
    assert_eq!(cash(&w) - before, income(&w) * Money::from(12));
    let mut ai = game.state().clone();
    Simulation::new(date).advance_days(&mut ai, 20, Some("ENG"));
    let decisions = &ai.script_state().enacted_decisions["FRA"];
    assert!(decisions.contains("b_levy") && decisions.contains("c_relief"));
    assert_eq!(ai.trade_projection().nodes, now.nodes);
}

fn subject_opening(files: &[(&str, &str)]) -> OpeningWorld {
    let mut overlays = vec![
        (
            "common/country_tags/third.txt",
            "CAS = \"countries/Fen.txt\"",
        ),
        (
            "history/countries/CAS - Lake.txt",
            "capital = 2 technology_group = belt",
        ),
        (
            "history/provinces/2 - Lark.txt",
            "owner = CAS controller = CAS add_core = CAS base_tax = 8 base_manpower = 5 base_production = 6 trade_goods = reed",
        ),
    ];
    overlays.extend_from_slice(files);
    opening(&overlays)
}

#[test]
fn conditional_dues_follow_the_current_owner_and_rollback_with_the_decision() {
    use augustus_core::sync::{SeatFrame, SeatSyncTarget};
    let game=subject_opening(&[
        ("common/static_modifiers/dues.txt","grant = { global_tax_income = 12 }"),
        ("common/subject_types/dues.txt","vassal = {
            modifier_subject = { modifier = grant trigger = { has_country_flag = due FROM = { tag = FRA } } }
            modifier_subject = { modifier = grant trigger = { NOT = { monthly_income = 100 } } }
            modifier_overlord = { modifier = grant trigger = { ROOT = { has_country_flag = due } } }
        }"),
        ("history/diplomacy/dues.txt","vassal = { first = FRA second = ENG start_date = 1444.11.11 }"),
        ("decisions/dues.txt","country_decisions = {
            fail = { effect = { set_country_flag = due change_tag = FRA } }
            due = { effect = { set_country_flag = due } }
            repeal = { effect = { clr_country_flag = due } }
        }"),
    ]);
    let date = game.start_date();
    let mut w = game.into_world();
    let frame = || SeatFrame {
        date,
        humans: &["ENG"],
        events: &[],
    };
    let (base, mut cursor) = w.extract_seat_baseline(
        SeatSyncTarget::Country("ENG".into()),
        &w.visibility_for(Some("ENG")),
        frame(),
    );
    assert_eq!(base.initial.budget.unwrap().tax, Money::from(2));
    let enact = |w: &mut World, id: &str| {
        w.execute(
            Command::EnactDecision {
                country: "ENG".into(),
                decision_id: id.into(),
            },
            date,
        )
    };
    let tax = |w: &World, tag: &str| w.country_monthly_budget(tag).unwrap().tax;
    assert!(enact(&mut w, "fail").is_err());
    assert_eq!(tax(&w, "ENG"), Money::from(2));
    assert!(
        w.extract_seat_delta(&mut cursor, frame(), &Default::default(), None)
            .budget
            .is_none()
    );
    enact(&mut w, "due").unwrap();
    assert_eq!(tax(&w, "ENG"), Money::from(3));
    assert_eq!(
        w.extract_seat_delta(&mut cursor, frame(), &Default::default(), None)
            .budget
            .unwrap()
            .tax,
        Money::from(3)
    );
    let before = tax(&w, "FRA");
    let other = tax(&w, "CAS");
    let mut ties = w.diplomacy().clone();
    ties.add_subject_type_since(
        "CAS",
        "ENG",
        &w.diplomacy_rules().subject_types["vassal"],
        Some(date),
    );
    w = w.with_diplomacy(ties);
    assert_eq!(tax(&w, "ENG"), Money::from(2));
    assert_eq!(tax(&w, "FRA"), before - Money::ONE);
    assert_eq!(tax(&w, "CAS"), other + Money::ONE);
    enact(&mut w, "repeal").unwrap();
    assert_eq!(tax(&w, "CAS"), other);
}

#[test]
fn subject_status_tracks_current_pair_without_stacking_or_recursion() {
    use augustus_core::sync::{SeatFrame, SeatSyncTarget};
    use augustus_core::{ModifierKey::*, ModifierSource, SavedGame};
    let game = subject_opening(&[
        ("common/static_modifiers/z.txt","all_nations = { land_forcelimit = 9 naval_forcelimit = 12 global_tax_income = 9 }
        subject_nation = { global_tax_income = -6 land_forcelimit = -3 naval_forcelimit = -6 }"),
        ("common/subject_types/z.txt","
        default = { modifier_subject = { modifier = subject_nation } }
        vassal = { copy_from = default modifier_subject = clear takes_diplo_slot = yes
            modifier_subject = { modifier = subject_nation trigger = { NOT = { unknown_condition = yes } } }
            modifier_subject = { modifier = subject_nation trigger = { NOT = { land_forcelimit = 100 } } }
            modifier_subject = { modifier = subject_nation trigger = {
                tag = ENG ROOT = { tag = ENG } FROM = { tag = FRA } overlord = { tag = FRA }
                OR = { unknown_condition = yes has_country_flag = due }
            } }
            modifier_subject = { modifier = subject_nation trigger = { has_country_flag = duplicate FROM = { tag = FRA } } }
        }
        tributary_state = { copy_from = default modifier_subject = clear can_send_tribute = yes
            modifier_subject = { modifier = subject_nation trigger = { overlord = { tag = FRA } } }
        }"),
        ("history/diplomacy/fees.txt","vassal = { first = FRA second = ENG start_date = 1444.11.11 }"),
        ("decisions/dues.txt","country_decisions = {
            due = { effect = { set_country_flag = due add_years_of_income = 1 } }
            duplicate = { effect = { set_country_flag = duplicate } }
        }"),
    ]);
    let date = game.start_date();
    let mut w = game.state().clone();
    let check = |w: &World, due: bool| {
        for key in [GlobalTaxIncome, LandForcelimitFlat, NavalForcelimitFlat] {
            let row = w.country_modifier_breakdown("ENG", key).unwrap();
            assert_eq!(
                row.entries
                    .iter()
                    .filter(|e| matches!(e.source, ModifierSource::SubjectStatus { .. }))
                    .count(),
                usize::from(due),
                "{key:?}"
            );
        }
        assert_eq!(
            w.country_naval_force_limit("ENG"),
            Some(if due { 6 } else { 12 })
        );
        let mut paid = w.clone();
        Simulation::new(date).advance_days(&mut paid, 20, None);
        assert_eq!(
            paid.country("ENG")
                .unwrap()
                .finances
                .last_settlement()
                .unwrap()
                .tax,
            Money::new(if due { 225 } else { 275 }, 2)
        );
    };
    check(&w, false);
    assert!(w.country("CAS").is_some());
    let frame = || SeatFrame {
        date,
        humans: &["ENG"],
        events: &[],
    };
    let (base, mut cursor) =
        w.extract_seat_baseline(SeatSyncTarget::Country("ENG".into()), &[2; 7], frame());
    assert_eq!(base.initial.budget.unwrap().tax, Money::new(275, 2));
    let release = |actor: &str| Command::ReleaseSubject {
        actor: actor.into(),
        target: "ENG".into(),
    };
    assert!(w.execute(release("CAS"), date).is_err());
    check(&w, false);
    let before = w.country("ENG").unwrap().finances.treasury();
    w.execute(
        Command::EnactDecision {
            country: "ENG".into(),
            decision_id: "due".into(),
        },
        date,
    )
    .unwrap();
    check(&w, true);
    assert_eq!(
        w.country("ENG").unwrap().finances.treasury() - before,
        w.country_monthly_budget("ENG").unwrap().total_income() * Money::from(12)
    );
    w.execute(
        Command::EnactDecision {
            country: "ENG".into(),
            decision_id: "duplicate".into(),
        },
        date,
    )
    .unwrap();
    check(&w, true);
    let delta = w.extract_seat_delta(&mut cursor, frame(), &Default::default(), None);
    assert_eq!(delta.budget.unwrap().tax, Money::new(225, 2));
    assert!(
        w.extract_seat_delta(&mut cursor, frame(), &Default::default(), None)
            .budget
            .is_none()
    );
    let save = SavedGame::capture(&w, &Simulation::new(date), "FRA");
    let mut w = save.restore(game.state()).unwrap().world;
    check(&w, true);
    w.execute(release("FRA"), date).unwrap();
    check(&w, false);
    for owner in ["FRA", "CAS"] {
        let mut ties = w.diplomacy().clone();
        ties.add_subject_type_since(
            owner,
            "ENG",
            &w.diplomacy_rules().subject_types["vassal"],
            Some(date),
        );
        check(&w.clone().with_diplomacy(ties), owner == "FRA");
    }
    let mut ties = w.diplomacy().clone();
    assert!(ties.add_opening_tributary("FRA", "ENG"));
    check(&w.with_diplomacy(ties), true);
}

#[test]
fn subject_dues_reach_wartime_recruitment_and_excess_maintenance() {
    // 月结精确到千分之一金币。固定年税相差 0.012，对应月税相差 0.001。
    for (tax, land, reason, margin_milli) in [
        ("0", 0, "recruitment_ordered", None),
        ("-13.488", 0, "recruitment_ordered", Some(1)),
        ("-13.5", 0, "recruitment_ordered", Some(0)),
        ("-13.512", 0, "maintenance_exceeds_tax", Some(-1)),
        ("0", -9, "force_limit_reached", None),
    ] {
        let game = subject_opening(&[
            (
                "common/static_modifiers/z.txt",
                &format!(
                    "all_nations = {{ land_forcelimit = 9 }} subject_nation = {{ global_tax_income = {tax} land_forcelimit = {land} }}"
                ),
            ),
            (
                "common/subject_types/z.txt",
                "vassal = { modifier_subject = { modifier = subject_nation trigger = { is_at_war = yes } } }",
            ),
        ]);
        let date = game.start_date();
        let mut w = game.state().clone();
        w.declare_war("CAS", "ENG", date).unwrap();
        let mut ties = w.diplomacy().clone();
        ties.add_subject_type_since(
            "FRA",
            "ENG",
            &w.diplomacy_rules().subject_types["vassal"],
            Some(date),
        );
        let mut w = w.with_diplomacy(ties);
        let budget = w.country_monthly_budget("ENG").unwrap();
        let mut paid = w.clone();
        Simulation::new(date).advance_days(&mut paid, 20, None);
        let bill = paid
            .country("ENG")
            .unwrap()
            .finances
            .last_settlement()
            .unwrap();
        assert_eq!(bill.army_maintenance, budget.army_maintenance);
        assert_eq!(bill.tax, budget.tax);
        let cash = w.country("ENG").unwrap().finances.treasury();
        let result = Simulation::new(date).advance_days(&mut w, 1, Some("CAS"));
        let recruit = &result
            .decisions
            .iter()
            .find(|d| d.country == "ENG")
            .unwrap()
            .recruit;
        assert_eq!(recruit.reason, reason);
        if let Some(margin) = margin_milli {
            assert_eq!(
                bill.tax - bill.army_maintenance - bill.state_maintenance,
                Money::new(margin, 3)
            );
            let order = w
                .recruitments()
                .values()
                .flatten()
                .find(|q| q.country == "ENG");
            assert_eq!(order.is_some(), margin >= 0);
            let spent = cash - w.country("ENG").unwrap().finances.treasury();
            assert_eq!(
                spent,
                order.map_or(Money::ZERO, |q| w.national_recruitment_cost("ENG", q.kind))
            );
        }
        assert_eq!(
            budget.tax,
            (Money::from(24) + tax.parse::<Money>().unwrap()) / Money::from(12)
        );
        assert_eq!(
            budget.excess_army_maintenance,
            if land == 0 {
                Money::ZERO
            } else {
                Money::new(35, 2)
            }
        );
    }
}

#[test]
fn joint_subject_limits_prices_and_stocks_decide_wartime_orders() {
    use augustus_core::{NavalRules, SavedGame, ShipDefinition, ShipKind, UnitKind};
    let game=subject_opening(&[
        ("common/static_modifiers/z.txt","all_nations = { land_forcelimit = 9 naval_forcelimit = 12 }
          subject_nation = { global_tax_income = -6 land_forcelimit = -9 naval_forcelimit = -6 }
          inflation = { infantry_cost = 0.01 light_ship_cost = 0.01 }
          war_exhaustion = { manpower_recovery_speed = -0.02 sailors_recovery_speed = -0.04 global_trade_goods_size_modifier = -0.02 }"),
        ("common/subject_types/z.txt","vassal = { modifier_subject = { modifier = subject_nation trigger = { has_country_flag = due } } }"),
        ("decisions/joint.txt","country_decisions = {
          mobilize = { ai_will_do = { factor = 0 } effect = { add_manpower = -15.5 add_treasury = -44.5 add_inflation = 10 add_war_exhaustion = 5 } }
          due = { ai_will_do = { factor = 0 } effect = { set_country_flag = due } }
          short = { ai_will_do = { factor = 0 } effect = { add_treasury = -0.001 } }
          desert = { ai_will_do = { factor = 0 } effect = { add_manpower = -0.001 } }
          reserve = { ai_will_do = { factor = 0 } effect = { add_treasury = 4.685 add_sailors = -1890 } }
          sea = { ai_will_do = { factor = 0 } effect = { add_sailors = -1850 } }
          missing = { ai_will_do = { factor = 0 } effect = { add_sailors = -1 } }
          reprice = { ai_will_do = { factor = 0 } effect = { add_inflation = 10 } }
        }"),
    ]);
    let date = game.start_date();
    let mut w = game.into_world().with_naval_rules(NavalRules {
        ports: [(5, 3)].into(),
        sailors_per_development: 100,
        recovery_months: 38,
        ships: [(
            "cutter".into(),
            ShipDefinition {
                id: "cutter".into(),
                kind: ShipKind::Light,
                dip_tech: 0,
                cost: Money::from(5),
                days: 60,
                sailors: 50,
                speed: Money::ONE,
                annual_maintenance: Money::ZERO,
                hull: 100,
                cannons: 10,
                trade_power: Money::ZERO,
            },
        )]
        .into(),
        ..Default::default()
    });
    w.declare_war("CAS", "ENG", date).unwrap();
    let mut ties = w.diplomacy().clone();
    ties.add_subject_type_since(
        "FRA",
        "ENG",
        &w.diplomacy_rules().subject_types["vassal"],
        Some(date),
    );
    let mut w = w.with_diplomacy(ties);
    let enact = |w: &mut World, id: &str| {
        w.execute(
            Command::EnactDecision {
                country: "ENG".into(),
                decision_id: id.into(),
            },
            date,
        )
        .unwrap();
    };
    let cash = |w: &World| w.country("ENG").unwrap().finances.treasury();
    let men = |w: &World| w.country_manpower("ENG").unwrap().available;
    let save = |w: &World| {
        serde_json::to_value(SavedGame::capture(w, &Simulation::new(date), "ENG")).unwrap()
    };
    let price = Money::new(55, 1);
    enact(&mut w, "mobilize");
    assert_eq!((cash(&w), men(&w)), (price, 1000));
    assert_eq!(
        w.quote_recruitment("ENG", 5, UnitKind::Infantry, date)
            .unwrap()
            .cost,
        price
    );
    let mut taxed = w.clone();
    enact(&mut taxed, "due");
    assert_eq!(w.country_land_force_limit("ENG"), Some(14));
    assert_eq!(taxed.country_land_force_limit("ENG"), Some(5));
    assert_eq!(taxed.country_naval_force_limit("ENG"), Some(6));
    assert_eq!(w.country_naval_force_limit("ENG"), Some(12));
    let bill = taxed.country_monthly_budget("ENG").unwrap();
    assert_eq!(bill.excess_army_maintenance, Money::new(35, 2));
    assert_eq!(bill.tax, Money::new(15, 1));
    for id in ["due", "short", "desert", ""] {
        let mut ai = w.clone();
        if !id.is_empty() {
            enact(&mut ai, id);
        }
        if id == "short" {
            assert_eq!(cash(&ai), price - Money::new(1, 3));
        }
        if id == "desert" {
            assert_eq!(men(&ai), 999);
        }
        let before = (cash(&ai), men(&ai));
        if matches!(id, "short" | "desert") {
            let old = save(&ai);
            ai.take_change_log();
            assert!(
                ai.execute(
                    Command::StartRecruitment {
                        country: "ENG".into(),
                        province: 5,
                        kind: UnitKind::Infantry,
                        class: Default::default(),
                        expected: None
                    },
                    date
                )
                .is_err()
            );
            assert_eq!(save(&ai), old);
            assert!(ai.change_log().domains.is_empty());
        }
        let day = Simulation::new(date).advance_days(&mut ai, 1, Some("CAS"));
        let recruit = &day
            .decisions
            .iter()
            .find(|d| d.country == "ENG")
            .unwrap()
            .recruit;
        assert_eq!(
            recruit.reason,
            match id {
                "due" => "force_limit_reached",
                "" => "recruitment_ordered",
                _ => "no_eligible_recruitment",
            }
        );
        assert_eq!(
            (cash(&ai), men(&ai)),
            if id.is_empty() {
                (Money::ZERO, 0)
            } else {
                before
            }
        );
    }
    let mut paid = w.clone();
    paid.start_recruitment("ENG", 5, UnitKind::Infantry, date)
        .unwrap();
    let order = paid.recruitment(5).unwrap().id();
    enact(&mut paid, "due");
    enact(&mut paid, "reprice");
    assert_eq!(
        paid.national_recruitment_cost("ENG", UnitKind::Infantry),
        Money::from(6)
    );
    assert_eq!(
        paid.cancel_recruitment("ENG", 5, order, date).unwrap().cost,
        price
    );
    assert_eq!((cash(&paid), men(&paid)), (price, 1000));
    let mut host_world = taxed.clone();
    let host = augustus_core::lockstep::Host::local(&mut host_world, 1, Some("ENG")).unwrap();
    let check = host
        .checkpoint(&host_world, &Simulation::new(date))
        .unwrap();
    let (restored, _, _) = check.clone().restore(&w, 1).unwrap();
    assert_eq!(restored.country_monthly_budget("ENG").as_ref(), Some(&bill));
    assert_eq!((cash(&restored), men(&restored)), (price, 1000));
    for protocol in 45..augustus_core::lockstep::PROTOCOL_VERSION {
        use augustus_core::lockstep::{Checkpoint, FrameError};
        let mut old = serde_json::to_value(&check).unwrap();
        old["protocol"] = protocol.into();
        let previous: Checkpoint = serde_json::from_value(old).unwrap();
        assert!(matches!(
            previous.restore(&w, 1),
            Err(FrameError::Checkpoint)
        ));
    }
    enact(&mut taxed, "reserve");
    let mut control = taxed.clone();
    Simulation::new(date).advance_days(&mut control, 20, None);
    // 期初国库 10.185，结余 0.815 后正好达到两倍船价。
    let settled = control
        .country("ENG")
        .unwrap()
        .finances
        .last_settlement()
        .unwrap();
    assert_eq!(settled.balance(), Money::new(815, 3));
    assert_eq!(settled.excess_maintenance, bill.excess_army_maintenance);
    assert_eq!(
        (cash(&control), control.sailors("ENG").0),
        (price * Money::TWO, 50)
    );
    for id in ["", "short", "missing"] {
        let mut ai = taxed.clone();
        if !id.is_empty() {
            enact(&mut ai, id);
        }
        Simulation::new(date).advance_days(&mut ai, 20, Some("CAS"));
        assert_eq!(ai.ship_queue(5).len(), usize::from(id.is_empty()));
        let expected = match id {
            "short" => (Money::new(10999, 3), 50),
            "missing" => (Money::from(11), 49),
            _ => (price, 0),
        };
        assert_eq!((cash(&ai), ai.sailors("ENG").0), expected);
    }
    enact(&mut w, "sea");
    assert_eq!(w.sailors("ENG").0, 50);
    assert_eq!(
        w.quote_ship("ENG", 5, ShipKind::Light, date).unwrap().cost,
        price
    );
    for id in ["short", "missing", ""] {
        let mut buyer = w.clone();
        if !id.is_empty() {
            enact(&mut buyer, id);
        }
        let old = save(&buyer);
        buyer.take_change_log();
        let order = buyer.execute(
            Command::BuildShip {
                country: "ENG".into(),
                province: 5,
                kind: ShipKind::Light,
            },
            date,
        );
        if id.is_empty() {
            order.unwrap();
            let paid = buyer.ship_queue(5).to_vec();
            assert_eq!(paid.len(), 1);
            enact(&mut buyer, "reprice");
            enact(&mut buyer, "due");
            assert_eq!(buyer.ship_queue(5), paid);
            assert_eq!((cash(&buyer), buyer.sailors("ENG").0), (Money::ZERO, 0));
        } else {
            assert!(order.is_err());
            assert_eq!(save(&buyer), old);
            assert!(buyer.change_log().domains.is_empty());
        }
    }
}
