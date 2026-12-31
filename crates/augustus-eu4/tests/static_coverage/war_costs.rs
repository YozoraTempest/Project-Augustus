// SPDX-License-Identifier: GPL-3.0-only
use super::*;

#[test]
#[ignore = "EU4_GAME_DIR"]
fn capital_level_on_real_paris() {
    let base = ContentStack::single_base(std::path::PathBuf::from(
        std::env::var_os("EU4_GAME_DIR").unwrap(),
    ));
    let results = [0, 1, 4].map(|level| {
        let (extra, _dir) = layer(
            "fort",
            &[(
                "common/static_modifiers/zz_forts.txt",
                &format!("capital_city = {{ fort_level = {level} }}"),
            )],
        );
        let game = if level == 1 {
            opening(&base).unwrap()
        } else {
            opening(&ContentStack::from_layers(
                [base.layers(), &[extra]].concat(),
            ))
            .unwrap()
        };
        let w = game.state();
        if level == 1 {
            let date = game.start_date();
            let mut actual = w.clone().with_opening_wars(
                vec![OpeningWarSpec {
                    started_on: date,
                    casus_belli: Default::default(),
                    attackers: vec![("ENG".into(), date)],
                    defenders: vec![("FRA".into(), date)],
                }],
                vec![],
            );
            let rules = &actual.military_rules().war_costs;
            assert_eq!(rules.city_growth, Some(Money::new(5, 2)));
            assert_eq!(rules.manpower_growth, Some(Money::new(1, 2)));
            assert_eq!(
                rules.blockaded[&ModifierKey::ShipRecruitSpeed],
                ModifierValue::Permille(200)
            );
            assert_eq!(
                rules.blockaded[&ModifierKey::RegimentRecruitSpeed],
                ModifierValue::Permille(200)
            );
            assert_eq!(
                rules.blockaded[&ModifierKey::ProvinceTradePowerModifier],
                ModifierValue::Permille(-1000)
            );
            assert_eq!(
                rules.blockaded[&ModifierKey::LocalMonthlyDevastation],
                ModifierValue::Flat(Money::new(25, 2))
            );
            assert_eq!(
                rules.total_blockaded[&ModifierKey::WarExhaustion],
                ModifierValue::Flat(Money::new(1, 1))
            );
            for key in [ModifierKey::GlobalTradePower, ModifierKey::TradeSteering] {
                assert_eq!(rules.total_blockaded[&key], ModifierValue::Permille(-750));
            }
            let quote = |w: &World| {
                w.quote_mercenary("FRA", "merc__local_free_company", 183, date)
                    .unwrap()
            };
            let normal = quote(&actual);
            actual.execute(taxes(true), date).unwrap();
            assert!(actual.war_taxes_active("FRA"));
            let discounted = quote(&actual);
            assert!(discounted.monthly < normal.monthly);
            actual.execute(taxes(false), date).unwrap();
            assert_eq!(quote(&actual), normal);
        }
        (
            w.province_fort_level(183),
            w.province_garrison_cap(183),
            w.siege_required_men(183),
        )
    });
    assert_eq!(
        results,
        [(0, 0, None), (1, 1000, Some(3000)), (4, 4000, Some(12000))]
    );
}

use augustus_core::{
    Command, SavedGame, Simulation, World,
    sync::{SeatFrame, SeatSyncTarget},
};

#[test]
fn additive_fort_survives_relocation_and_reinforces_only_at_month_start() {
    let (low, _a) = layer(
        "low",
        &[(
            "common/static_modifiers/z.txt",
            "capital_city = { fort_level = 4 } city = { garrison_growth = 0.5 } manpower = { garrison_growth = 0.7 }",
        )],
    );
    let (high, _b) = layer(
        "high",
        &[
            (
                "common/static_modifiers/a.txt",
                "capital_city = { fort_level = 1 } city = { garrison_growth = 0.0502 } manpower = { garrison_growth = 0.0101 }",
            ),
            (
                "common/buildings/watch.txt",
                "watch = { cost = 10 time = 1 modifier = { fort_level = 2 } }",
            ),
            (
                "history/provinces/2 - Lark.txt",
                "owner = FRA controller = FRA add_core = FRA base_tax = 8 base_production = 6 base_manpower = 5 watch = yes",
            ),
        ],
    );
    let game = opening(&stack(&[low, high])).unwrap();
    let mut w = game.state().clone();
    let mut sim = Simulation::new(game.start_date());
    let fort = |w: &World, id| {
        (
            w.province_fort_level(id),
            w.province_garrison_cap(id),
            w.siege_required_men(id),
        )
    };
    assert_eq!(fort(&w, 2), (3, 3000, Some(9000)));
    w.set_capital("FRA", 1).unwrap();
    assert_eq!(fort(&w, 2), (2, 2000, Some(6000)));
    assert_eq!(fort(&w, 1), (1, 1000, Some(3000)));
    w.set_capital("FRA", 2).unwrap();
    assert_eq!(fort(&w, 1), (0, 0, None));
    assert_eq!(w.province_garrison(2), Some(2000));
    w.set_fort_mothballed(2, true).unwrap();
    assert_eq!(w.siege_required_men(2), Some(1000));
    w.set_fort_mothballed(2, false).unwrap();
    sim.advance_days(&mut w, 19, Some("FRA"));
    assert_eq!(w.province_garrison(2), Some(0));
    let mut restored = SavedGame::capture(&w, &sim, "FRA")
        .restore(game.state())
        .unwrap();
    restored
        .simulation
        .advance_days(&mut restored.world, 1, Some("FRA"));
    assert_eq!(restored.world.province_garrison(2), Some(302));
}

fn taxes(active: bool) -> Command {
    Command::SetWarTaxes {
        country: "FRA".into(),
        active,
        monthly_mil: 2,
    }
}

#[test]
fn war_taxes_follow_private_switch_and_reprice_active_companies_once() {
    let (rules, _dir) = layer(
        "war",
        &[
            (
                "common/mercenary_companies/reed.txt",
                "reed = { min_size = 4 cost_modifier = 0.75 }",
            ),
            (
                "common/static_modifiers/war.txt",
                "war_taxes = { land_maintenance_modifier = -0.15 naval_maintenance_modifier = -0.15 merc_maintenance_modifier = -0.05 }",
            ),
            (
                "decisions/credit.txt",
                "country_decisions = { credit = { effect = { add_mil_power = 30 } ai_will_do = { factor = 0 } } }",
            ),
        ],
    );
    let game = opening(&stack(&[rules])).unwrap();
    let date = game.start_date();
    let mut w = game.state().clone();
    w.execute(
        Command::EnactDecision {
            country: "FRA".into(),
            decision_id: "credit".into(),
        },
        date,
    )
    .unwrap();
    w.execute(taxes(true), date).unwrap();
    assert!(w.war_taxes_enabled("FRA"));
    assert!(!w.war_taxes_active("FRA"));
    assert_eq!(w.war_taxes_due("FRA"), 0);
    w.execute(taxes(false), date).unwrap();
    w.declare_war("ENG", "FRA", date).unwrap();
    let frame = || SeatFrame {
        date,
        humans: &["FRA", "ENG"],
        events: &[],
    };
    let seat = |tag: &str| {
        w.extract_seat_baseline(
            SeatSyncTarget::Country(tag.into()),
            &w.visibility_for(Some(tag)),
            frame(),
        )
    };
    let (base, mut own) = seat("FRA");
    let (_, mut other) = seat("ENG");
    let mut mirror = game.state().clone();
    mirror
        .apply_authoritative_baseline(game.state(), &base)
        .unwrap();
    let quote = |w: &World| w.quote_mercenary("FRA", "reed", 2, date).unwrap();
    let full = quote(&w);
    w.take_change_log();
    w.execute(taxes(true), date).unwrap();
    let update = w.extract_seat_delta(&mut own, frame(), w.change_log(), None);
    let hidden = w.extract_seat_delta(&mut other, frame(), w.change_log(), None);
    assert!(
        !serde_json::to_string(&hidden)
            .unwrap()
            .contains("war_taxes")
    );
    mirror
        .apply_authoritative_patch(game.state(), &update)
        .unwrap();
    assert!(mirror.war_taxes_active("FRA"));
    let taxed = quote(&w);
    assert_eq!(quote(&mirror), taxed);
    assert_eq!(
        taxed.monthly,
        full.monthly * Money::new(85, 2) * Money::new(95, 2)
    );
    assert!(w.hire_mercenary("FRA", &full, date).is_err());
    let id = w.hire_mercenary("FRA", &taxed, date).unwrap();
    let mut sim = Simulation::new(date);
    sim.advance_days(
        &mut w,
        date.days_until(taxed.task.completes_on).try_into().unwrap(),
        Some("FRA"),
    );
    assert!(w.capture_mercenaries().contracts[&id].arrived);
    let bytes = serde_json::to_vec(&SavedGame::capture(&w, &sim, "FRA")).unwrap();
    let mut restored = serde_json::from_slice::<SavedGame>(&bytes)
        .unwrap()
        .restore(game.state())
        .unwrap();
    let broken = String::from_utf8(bytes)
        .unwrap()
        .replace("\"war_taxes\":true", "\"war_taxes\":1");
    assert!(serde_json::from_str::<SavedGame>(&broken).is_err());
    assert!(restored.world.war_taxes_enabled("FRA"));
    restored
        .world
        .execute(taxes(false), sim.clock().date())
        .unwrap();
    assert_eq!(
        restored.world.capture_mercenaries().contracts[&id].quote,
        taxed
    );
    let bill = |w: &World| {
        w.country_monthly_budget("FRA")
            .unwrap()
            .base_army_maintenance
    };
    assert_eq!(
        bill(&w),
        (bill(&restored.world) - full.monthly) * Money::new(85, 2) + taxed.monthly
    );
    let mil = |w: &World| w.country("FRA").unwrap().monarch_power.mil;
    let expected = mil(&restored.world);
    assert_eq!(mil(&w), expected);
    let expected_bill = |world: &World| {
        world
            .forecast_country_monthly_budget("FRA", sim.clock().date())
            .unwrap()
            .army_maintenance
    };
    let billed = [expected_bill(&w), expected_bill(&restored.world)];
    let days = 31;
    sim.advance_days(&mut w, days, Some("FRA"));
    restored
        .simulation
        .advance_days(&mut restored.world, days, Some("FRA"));
    assert_eq!(mil(&w) + 2, mil(&restored.world));
    let paid = |w: &World| {
        w.country("FRA")
            .unwrap()
            .finances
            .last_settlement()
            .unwrap()
            .army_maintenance
    };
    assert_eq!([paid(&w), paid(&restored.world)], billed);
    assert!(paid(&w) < paid(&restored.world));
}

#[test]
fn missing_and_explicit_zero_replace_whole_war_sections() {
    let (first, _a) = layer(
        "first",
        &[(
            "common/static_modifiers/z.txt",
            "capital_city = { fort_level = 4 } city = { garrison_growth = 0.09 } manpower = { garrison_growth = 0.06 } blockaded = { regiment_recruit_speed = 0.3 } total_blockaded = { global_trade_power = -0.3 } war_taxes = { land_maintenance_modifier = -0.3 }",
        )],
    );
    let (last, _b) = layer(
        "last",
        &[(
            "common/static_modifiers/a.txt",
            "capital_city = { } city = { garrison_growth = 0 } manpower = { } blockaded = { ship_recruit_speed = 0 } total_blockaded = { trade_steering = 0 } war_taxes = { merc_maintenance_modifier = -0.2 }",
        )],
    );
    let game = opening(&stack(&[first, last])).unwrap();
    let mut w = game.state().clone();
    assert_eq!(w.province_fort_level(2), 0);
    assert_eq!(w.garrison_growth_rate(2), Some(Money::ZERO));
    let rules = &w.military_rules().war_costs;
    assert_eq!(rules.city_growth, Some(Money::ZERO));
    assert_eq!(rules.manpower_growth, None);
    assert_eq!(
        rules.blockaded,
        [(ModifierKey::ShipRecruitSpeed, ModifierValue::Permille(0))].into()
    );
    assert_eq!(
        rules.total_blockaded,
        [(ModifierKey::TradeSteering, ModifierValue::Permille(0))].into()
    );
    let date = game.start_date();
    w.declare_war("ENG", "FRA", date).unwrap();
    let before = w.country_monthly_budget("FRA").unwrap().army_maintenance;
    assert!(before > Money::ZERO);
    w.execute(taxes(true), date).unwrap();
    assert_eq!(
        w.country_monthly_budget("FRA").unwrap().army_maintenance,
        before
    );
    assert_eq!(
        w.country_modifier_breakdown("FRA", ModifierKey::MercMaintenanceModifier)
            .unwrap()
            .permille_total,
        -200
    );
}

#[test]
fn war_taxes_replay_after_checkpoint_and_reject_another_country() {
    use augustus_core::{
        EventSink,
        lockstep::{FrameError, Host, Proposal, Seat},
    };
    let game = opening(&stack(&[])).unwrap();
    let mut w = game.state().clone();
    let mut sim = Simulation::new(game.start_date());
    let seats = [(1, "FRA"), (2, "ENG")].map(|(id, tag)| {
        (
            id,
            Seat {
                country: tag.into(),
                peer: Some(id),
            },
        )
    });
    let mut host = Host::new(&mut w, 1, seats.into(), false, 0).unwrap();
    let proposal = |seat, sequence, active| Proposal {
        generation: 1,
        seat,
        sequence,
        command: taxes(active),
    };
    assert!(matches!(
        host.submit(2, proposal(2, 1, true)),
        Err(FrameError::Actor(2))
    ));
    host.submit(1, proposal(1, 1, true)).unwrap();
    let mut sink = EventSink::for_commit();
    host.seal(&mut w, &mut sim, vec![], false, &mut sink)
        .unwrap();
    let (mut replica_world, mut replica_sim, mut replica) = host
        .checkpoint(&w, &sim)
        .unwrap()
        .restore(game.state(), 4)
        .unwrap();
    assert!(replica_world.war_taxes_enabled("FRA"));
    host.submit(1, proposal(1, 2, false)).unwrap();
    let (frame, _) = host
        .seal(&mut w, &mut sim, vec![], false, &mut sink)
        .unwrap();
    replica.insert(frame).unwrap();
    replica
        .apply_next(&mut replica_world, &mut replica_sim, &mut sink)
        .unwrap()
        .unwrap();
    assert!(!w.war_taxes_enabled("FRA"));
    assert_eq!(
        replica_world.country("FRA").unwrap().finances,
        w.country("FRA").unwrap().finances
    );
}

#[test]
fn v28_capital_stock_obeys_current_fort_capacity_without_hiding_an_invalid_siege() {
    let game = opening(&stack(&[])).unwrap();
    let w = game.state();
    assert_eq!(w.country("FRA").unwrap().capital, Some(2));
    assert_eq!(w.military_rules().war_costs.capital_level, None);
    let sim = Simulation::new(game.start_date());
    let mut data = serde_json::to_value(SavedGame::capture(w, &sim, "FRA")).unwrap();
    data["provinces"]["2"]["garrison"] = serde_json::json!(1000);
    let restore = |data| {
        serde_json::from_value::<SavedGame>(data)
            .unwrap()
            .restore(w)
    };
    let restored = restore(data.clone()).unwrap().world;
    assert_eq!(restored.province_garrison(2), None);
    let again = SavedGame::capture(&restored, &sim, "FRA")
        .restore(w)
        .unwrap();
    assert_eq!(again.world.province_garrison(2), None);
    let mut foreign = data.clone();
    foreign["provinces"]["1"]["garrison"] = serde_json::json!(1000);
    assert!(restore(foreign).is_err());
    data["provinces"]["2"]["fort_mothballed"] = serde_json::json!(true);
    assert!(restore(data).is_err());
}

fn capital_game(level: i32) -> OpeningWorld {
    let (content, _root) = layer(
        "watch",
        &[(
            "common/static_modifiers/z.txt",
            &format!(
                "all_nations = {{ land_forcelimit = 14 }} capital_city = {{ fort_level = {level} }} difficulty_hard_ai = {{ siege_ability = 0.1 }}"
            ),
        )],
    );
    opening(&stack(&[content])).unwrap()
}

fn invade_capital(w: &mut World, sim: &mut Simulation) {
    let army = |tag: &str| w.armies().values().find(|a| a.country == tag).unwrap().id();
    let (attack, defend) = (army("FRA"), army("ENG"));
    w.move_army("ENG", defend, 6, sim.clock().date()).unwrap();
    sim.advance_days(w, 20, None);
    w.declare_war("FRA", "ENG", sim.clock().date()).unwrap();
    w.move_army("FRA", attack, 5, sim.clock().date()).unwrap();
}

fn capital_siege() -> (World, SavedGame) {
    let game = capital_game(2);
    let mut sim = Simulation::new(game.start_date());
    let mut w = game.into_world();
    invade_capital(&mut w, &mut sim);
    let zero = capital_game(0);
    let idle = SavedGame::capture(&w, &sim, "FRA")
        .restore(zero.state())
        .unwrap();
    assert_eq!(idle.world.province_garrison(5), None);
    sim.advance_days(&mut w, 444, None);
    let save = SavedGame::capture(&w, &sim, "FRA");
    (w, save)
}

#[test]
fn saved_capital_siege_keeps_the_phase_when_the_positive_limit_falls() {
    let (w, save) = capital_siege();
    let zero = capital_game(0);
    let mut expected = w.province_siege(5).unwrap().clone();
    assert_eq!((expected.days, expected.status), (7, 12));
    assert!(matches!(
        save.clone().restore(zero.state()),
        Err(augustus_core::SaveError::InvalidWorld(
            augustus_core::WorldError::InvalidSiege { province: 5 }
        ))
    ));
    let one = capital_game(1);
    let mut loaded = save.clone().restore(one.state()).unwrap();
    expected.status = 11;
    assert_eq!(loaded.world.province_siege(5), Some(&expected));
    assert_eq!(loaded.world.province_garrison(5), Some(1000));
    assert_eq!(
        loaded.world.province(5).unwrap().controller.as_deref(),
        Some("ENG")
    );
    let mut replay = SavedGame::capture(&loaded.world, &loaded.simulation, "FRA")
        .restore(one.state())
        .unwrap();
    for state in [&mut loaded, &mut replay] {
        state.simulation.advance_days(&mut state.world, 33, None);
        assert_eq!(state.world.province_siege(5).unwrap().days, 10);
        assert_eq!(
            state.world.province(5).unwrap().controller.as_deref(),
            Some("ENG")
        );
    }
    assert_eq!(
        loaded.world.province_siege(5),
        replay.world.province_siege(5)
    );
    assert_eq!(
        loaded.world.country("FRA").unwrap().finances,
        replay.world.country("FRA").unwrap().finances
    );
    for (path, value) in [
        ("/provinces/5/siege/status", serde_json::json!(13)),
        ("/provinces/5/siege/last_roll", serde_json::Value::Null),
        ("/provinces/5/siege/besieger", serde_json::json!("ENG")),
        ("/provinces/5/garrison", serde_json::Value::Null),
        ("/wars/active", serde_json::json!({})),
        ("/military/armies", serde_json::json!({})),
    ] {
        let mut broken = serde_json::to_value(&save).unwrap();
        *broken.pointer_mut(path).unwrap() = value;
        assert!(
            serde_json::from_value::<SavedGame>(broken)
                .unwrap()
                .restore(one.state())
                .is_err(),
            "{path}"
        );
    }
}

#[test]
fn v28_unbuilt_capital_resumes_only_the_current_occupation_phase() {
    use serde_json::json;

    let (_, save) = capital_siege();
    // 重建旧规则的一团驻军。当前二级首都的 1670 人不符合该来源。
    let mut old = serde_json::to_value(save).unwrap();
    old["provinces"]["5"]["garrison"] = json!(990);
    let restore = |data, world: &World| {
        serde_json::from_value::<SavedGame>(data)
            .unwrap()
            .restore(world)
    };
    let game = capital_game(0);
    let content = game.state();
    for (path, bad) in [
        ("/provinces/5/controller", json!("FRA")),
        ("/provinces/5/fort_mothballed", json!(true)),
        (
            "/provinces/5/occupation",
            json!({"occupier":"FRA","days":1}),
        ),
        ("/provinces/5/garrison", json!(0)),
        ("/provinces/5/garrison", json!(null)),
        ("/provinces/5/siege/status", json!(13)),
        ("/provinces/5/siege/breaches", json!(4)),
        ("/provinces/5/siege/days", json!(30)),
        ("/provinces/5/siege/last_roll", json!(null)),
        ("/provinces/5/siege/last_roll", json!(15)),
        ("/provinces/5/siege/last_result", json!("surrender")),
        ("/provinces/5/siege/besieger", json!("ENG")),
        ("/wars/active", json!({})),
        ("/military/armies", json!({})),
    ] {
        let mut broken = old.clone();
        *broken.pointer_mut(path).unwrap() = bad;
        assert!(restore(broken, content).is_err(), "{path}");
    }
    // 同一进攻方由困难 AI 控制后，阶段变短，不能按 30 日占领恢复。
    let mut faster = restore(old.clone(), capital_game(2).state()).unwrap();
    faster
        .world
        .configure_campaign(
            augustus_core::campaign::CampaignOptions::parse("hard", "off", None).unwrap(),
        )
        .unwrap();
    faster.world.set_local_control(Some("ENG"));
    assert_eq!(faster.world.siege_phase_days(5), 27);
    assert!(matches!(
        SavedGame::capture(&faster.world, &faster.simulation, "ENG").restore(content),
        Err(augustus_core::SaveError::InvalidWorld(
            augustus_core::WorldError::InvalidSiege { province: 5 }
        ))
    ));

    let mut moved = old.clone();
    let eng = moved["countries"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|c| c["tag"] == "ENG")
        .unwrap();
    eng["capital"] = json!(6);
    assert!(restore(moved, content).is_err());

    let mut first = old.clone();
    first["provinces"]["5"]["siege"] = json!({
        "besieger":"FRA", "days":7, "status":0, "breaches":0,
        "last_roll":null, "last_result":null
    });
    let mut leaving = restore(first, content).unwrap();
    let attack = leaving
        .world
        .armies()
        .values()
        .find(|a| a.country == "FRA")
        .unwrap()
        .id();
    leaving
        .world
        .move_army("FRA", attack, 4, leaving.simulation.clock().date())
        .unwrap();
    leaving.simulation.advance_days(&mut leaving.world, 1, None);
    assert!(leaving.world.province(5).unwrap().occupation.is_none());

    let mut rolled = old.clone();
    rolled["provinces"]["5"]["siege"]["days"] = json!(0);
    let mut fresh = restore(rolled, content).unwrap();
    assert!(fresh.world.province(5).unwrap().occupation.is_none());
    fresh.simulation.advance_days(&mut fresh.world, 1, None);
    assert_eq!(
        fresh
            .world
            .province(5)
            .unwrap()
            .occupation
            .as_ref()
            .unwrap()
            .days,
        1
    );

    let mut loaded = restore(old, content).unwrap();
    let [record] = loaded.resumed_capital_occupations.as_slice() else {
        panic!()
    };
    assert_eq!(
        (record.province, record.garrison, record.siege.status),
        (5, 990, 12)
    );
    let (w, sim) = (&mut loaded.world, &mut loaded.simulation);
    assert_eq!(w.province_garrison(5), None);
    assert_eq!(w.siege_required_men(5), None);
    assert!(w.province_siege(5).is_none());
    assert_eq!(w.province(5).unwrap().occupation.as_ref().unwrap().days, 7);
    let mut again = SavedGame::capture(w, sim, "FRA").restore(content).unwrap();
    assert!(again.resumed_capital_occupations.is_empty());
    again.simulation.advance_days(&mut again.world, 22, None);
    let p = again.world.province(5).unwrap();
    assert_eq!(p.controller.as_deref(), Some("ENG"));
    assert_eq!(p.occupation.as_ref().unwrap().days, 29);
    let before = again.world.traditions("FRA");
    again.simulation.advance_days(&mut again.world, 1, None);
    assert_eq!(
        again.world.province(5).unwrap().controller.as_deref(),
        Some("FRA")
    );
    assert_eq!(again.world.traditions("FRA"), before);

    resume_with_ai_and_reassignment(w, sim, content);
}

fn resume_with_ai_and_reassignment(w: &mut World, sim: &mut Simulation, content: &World) {
    use augustus_core::{
        EventSink,
        lockstep::{Control, Host, Seat},
    };

    let mut host = Host::new(
        w,
        1,
        [(
            1,
            Seat {
                country: "FRA".into(),
                peer: Some(1),
            },
        )]
        .into(),
        true,
        0,
    )
    .unwrap();
    let (mut peer, mut clock, mut replica) = host
        .checkpoint(w, sim)
        .unwrap()
        .restore(content, 4)
        .unwrap();
    let mut sink = EventSink::for_commit();
    for day in 1..=33 {
        let controls = match day {
            1 => vec![Control::Pause(false)],
            24 => vec![Control::Assign {
                seat: 1,
                peer: None,
            }],
            32 => vec![Control::Assign {
                seat: 1,
                peer: Some(2),
            }],
            _ => vec![],
        };
        let (frame, outcome) = host.seal(w, sim, controls, true, &mut sink).unwrap();
        assert_eq!(outcome.days, 1);
        replica.insert(frame).unwrap();
        replica
            .apply_next(&mut peer, &mut clock, &mut sink)
            .unwrap()
            .unwrap();
    }
    assert_eq!(replica.seat_for_peer(2), Some(1));
    assert_eq!(
        serde_json::to_value(SavedGame::capture_observing(w, sim)).unwrap(),
        serde_json::to_value(SavedGame::capture_observing(&peer, &clock)).unwrap()
    );
}

#[test]
fn native_capital_occupation_requires_a_reader_that_keeps_its_days() {
    use serde_json::json;

    let game = capital_game(0);
    let mut sim = Simulation::new(game.start_date());
    let mut w = game.state().clone();
    let capture = |world: &World, sim: &Simulation| {
        serde_json::to_value(SavedGame::capture(world, sim, "FRA")).unwrap()
    };
    let restore = |data| {
        serde_json::from_value::<SavedGame>(data)
            .unwrap()
            .restore(game.state())
    };
    let marker = json!({"war_taxes":0, "truce_victors":0});
    let mut idle = capture(&w, &sim);
    assert!(idle.get("required_state").is_none());
    idle["required_state"] = marker.clone();
    assert!(restore(idle).is_err());

    invade_capital(&mut w, &mut sim);
    for _ in 0..60 {
        sim.advance_days(&mut w, 1, None);
        if w.province(5).unwrap().occupation.is_some() {
            break;
        }
    }
    sim.advance_days(&mut w, 6, None);
    let active = capture(&w, &sim);
    assert_eq!(active["provinces"]["5"]["occupation"]["days"], 7);
    assert_eq!(active["required_state"], marker);
    let mut unmarked = active.clone();
    unmarked.as_object_mut().unwrap().remove("required_state");
    for data in [unmarked, active.clone()] {
        let mut loaded = restore(data).unwrap();
        assert_eq!(capture(&loaded.world, &loaded.simulation), active);
        loaded.simulation.advance_days(&mut loaded.world, 23, None);
        assert_eq!(
            loaded.world.province(5).unwrap().controller.as_deref(),
            Some("FRA")
        );
        assert!(
            capture(&loaded.world, &loaded.simulation)
                .get("required_state")
                .is_none()
        );
    }
    for (path, value) in [
        ("/provinces/5/occupation", json!(null)),
        ("/provinces/5/occupation/days", json!(30)),
        ("/provinces/5/occupation/occupier", json!("ENG")),
        ("/required_state/truce_victors", json!(1)),
        ("/wars/active", json!({})),
    ] {
        let mut bad = active.clone();
        *bad.pointer_mut(path).unwrap() = value;
        assert!(restore(bad).is_err(), "{path}");
    }
    w.execute(taxes(true), sim.clock().date()).unwrap();
    let mut mixed = capture(&w, &sim);
    assert_eq!(
        mixed["required_state"],
        json!({"war_taxes":1,"truce_victors":0})
    );
    assert!(
        restore(mixed.clone())
            .unwrap()
            .world
            .war_taxes_enabled("FRA")
    );
    mixed["required_state"] = marker;
    assert!(restore(mixed).is_err());
    w.execute(taxes(false), sim.clock().date()).unwrap();
    w.set_capital("ENG", 6).unwrap();
    let other = capture(&w, &sim);
    assert_eq!(other["provinces"]["5"]["occupation"]["days"], 7);
    assert!(other.get("required_state").is_none());
}

#[test]
fn assault_landing_and_flagship_terms_follow_the_visible_layer() {
    use augustus_core::revolution::guard::RegimentClass::{Janissary, Marine};
    let (first, _f) = layer(
        "first",
        &[
            (
                "common/technologies/dip.txt",
                "technology = { year = 1444 may_build_flagships = yes }",
            ),
            (
                "common/defines/navy.lua",
                "NDefines.NMilitary.FLAGSHIP_REQUIRED_NAVY_SIZE_IN_SAILORS = 1500
 NDefines.NMilitary.FLAGSHIP_COST_DUCATS = 100
 NDefines.NMilitary.FLAGSHIP_COST_SAILORS = 300
 NDefines.NMilitary.FLAGSHIP_BUILDTIME = 730
 NDefines.NMilitary.UNLOAD_COST_ENEMY = 48
 NDefines.NCountry.PS_ASSAULT = 7",
            ),
            (
                "common/static_modifiers/a.txt",
                "base_values={ max_flagships=2 } inflation={ flagship_cost=0.02 }
 marine_regiment={regiment_disembark_speed=2} janissary_regiment={assault_fort_ability=0.5}",
            ),
        ],
    );
    for (layer_text, cap, price, speed, damage) in [
        ("", 2, Some(20), 2000, 500),
        (
            "base_values={max_flagships=1} inflation={flagship_cost=0.01} marine_regiment={regiment_disembark_speed=0.25} janissary_regiment={assault_fort_ability=-1}",
            1,
            Some(10),
            250,
            -1000,
        ),
        (
            "base_values={max_flagships=0} inflation={flagship_cost=0} marine_regiment={regiment_disembark_speed=0} janissary_regiment={assault_fort_ability=0}",
            0,
            Some(0),
            0,
            0,
        ),
        (
            "base_values={} inflation={} marine_regiment={} janissary_regiment={}",
            0,
            None,
            0,
            0,
        ),
    ] {
        let (last, _l) = layer("last", &[("common/static_modifiers/z.txt", layer_text)]);
        let game = opening(&stack(&[first.clone(), last])).unwrap();
        let w = game.state();
        assert_eq!(w.flagship_capacity("FRA"), cap);
        assert_eq!(
            w.economy_rules()
                .unit_cost_per_inflation
                .get(&ModifierKey::FlagshipCost)
                .copied(),
            price
        );
        assert_eq!(w.regiment_effects(Marine).disembark_speed, speed);
        assert_eq!(w.regiment_effects(Janissary).assault_fort_ability, damage);
        assert_eq!(w.military_rules().war_costs.assault_cost, Some(7));
        assert_eq!(w.naval_rules().unload_enemy, Some(48));
        let terms = w.naval_rules().flagship.unwrap();
        assert_eq!(
            (
                terms.dip_tech,
                terms.sailors,
                terms.days,
                terms.required_sailors,
                terms.cost
            ),
            (0, 300, 730, 1500, Money::from(100))
        );
    }
}

#[test]
fn assault_needs_a_live_fort_and_its_own_binding_even_with_war_taxes() {
    use serde_json::json;

    let (_, save) = capital_siege();
    let mut data = serde_json::to_value(save).unwrap();
    data["provinces"]["5"]["garrison"] = json!(990);
    data["provinces"]["5"]["siege"]["breaches"] = json!(1);
    let restore = |data, level| {
        serde_json::from_value::<SavedGame>(data)
            .unwrap()
            .restore(capital_game(level).state())
    };
    let assault = Command::AssaultFort {
        country: "FRA".into(),
        province: 5,
    };
    let mut plain = restore(data.clone(), 0).unwrap();
    assert_eq!(plain.resumed_capital_occupations[0].siege.breaches, 1);
    assert_eq!(plain.world.quote_assault("FRA", 5), None);
    assert!(
        plain
            .world
            .execute(assault.clone(), plain.simulation.clock().date())
            .is_err()
    );

    let mut fortified = restore(data, 2).unwrap();
    let date = fortified.simulation.clock().date();
    fortified.world.execute(taxes(true), date).unwrap();
    fortified.world.execute(assault, date).unwrap();
    let active = serde_json::to_value(SavedGame::capture(
        &fortified.world,
        &fortified.simulation,
        "FRA",
    ))
    .unwrap();
    assert_eq!(active["required_state"]["war_taxes"], 1);
    assert!(!active["special_bindings"].as_array().unwrap().is_empty());
    let restored = restore(active.clone(), 2).unwrap();
    assert!(restored.world.war_taxes_enabled("FRA"));
    assert!(restored.world.province_siege(5).unwrap().assault.is_some());
    assert!(restore(active.clone(), 0).is_err());

    // 删除配对记录后，强攻不能伪装成旧版首都围城。
    let mut missing = active;
    missing["special_bindings"] = json!([]);
    assert!(restore(missing.clone(), 2).is_err());
    assert!(restore(missing, 0).is_err());
}
