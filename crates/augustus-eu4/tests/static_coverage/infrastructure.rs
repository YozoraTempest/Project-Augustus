// SPDX-License-Identifier: GPL-3.0-only
use super::*;
use augustus_core::{Command, GameDate, SavedGame, Simulation, World};

fn game(effects: &str) -> OpeningWorld {
    let (mut l, _dir) = layer(
        "Leviathan",
        &[
            (
                "common/defines/z.lua",
                "NDefines.NCountry.EXPAND_INFRASTRUCTURE_DEV_LIMIT = 15\nNDefines.NGovernment = { EXPAND_INFRASTRUCTURE_ADM_COST = 50 }",
            ),
            (
                "common/static_modifiers/site.txt",
                &format!("expanded_infrastructure = {{ {effects} }}"),
            ),
            (
                "common/buildings/site.txt",
                "manufactory = { cost = 100 time = 12 }
                 mill = { manufactory = { reed } }
                 forge = { manufactory = { all } }
                 kiln = { manufactory = { clay } }
                 fort_15th = { cost = 10 time = 1 modifier = { fort_level = 2 } }",
            ),
            ("common/great_projects/site.txt","archive = { start = 1 date = 1400.1.1 starting_tier = 0 tier_0 = { } tier_1 = { upgrade_time = { days = 20 } cost_to_upgrade = { factor = 100 } } }"),
            ("history/provinces/3 - Gale.txt","owner = FRA controller = FRA add_core = FRA base_tax = 8 base_production = 6 base_manpower = 5 trade_goods = reed fort_15th = yes"),
            ("map/area.txt","island = { 1 2 } mainland = { 3 4 5 6 }"),
            ("common/static_modifiers/a.txt","city = { allowed_num_of_buildings = 2 allowed_num_of_manufactories = 1 garrison_growth = 0.05 } manpower = { garrison_growth = 0.01 } base_values = { governing_capacity = 200 land_forcelimit = 24 } expanded_infrastructure = { local_tax_modifier = 5 }"),
            (
                "decisions/site.txt",
                "country_decisions = { fund = { potential = { tag = FRA } effect = { add_adm_power = 200 add_treasury = 500 } }
                    grow = { ai_will_do = { factor = 0 } potential = { tag = FRA } effect = { 1 = { add_base_tax = 11 } } }
                    lose = { ai_will_do = { factor = 0 } potential = { tag = FRA } effect = { 1 = { add_base_tax = -1 } } }
                    shrink = { ai_will_do = { factor = 0 } potential = { tag = FRA } effect = { 1 = { add_base_tax = -4 } } }
                    frontier = { ai_will_do = { factor = 0 } potential = { tag = FRA } effect = { 3 = { cede_province = ENG } } }
                    cede = { ai_will_do = { factor = 0 } potential = { tag = FRA } effect = { 1 = { cede_province = ENG } } }
                    store = { ai_will_do = { factor = 0 } potential = { tag = FRA } effect = { add_adm_power = 1500 } }
                    drift = { ai_will_do = { factor = 0 } potential = { tag = FRA } effect = { 1 = { add_local_autonomy = 40 } } }
                }",
            ),
        ],
    );
    l.kind = LayerKind::Dlc;
    opening(&stack(&[l])).unwrap()
}
fn fund(w: &mut World, d: GameDate) {
    w.execute(
        Command::EnactDecision {
            country: "FRA".into(),
            decision_id: "fund".into(),
        },
        d,
    )
    .unwrap();
}
fn order(w: &World, expand: bool) -> Command {
    Command::ChangeInfrastructure {
        country: "FRA".into(),
        expected: w.quote_infrastructure("FRA", 1, expand).unwrap(),
    }
}
#[test]
fn infrastructure_paid_month() {
    let g = game("local_tax_modifier = 0.5");
    let d = g.start_date();
    let mut w = g.state().clone();
    fund(&mut w, d);
    let mut plain = w.clone();
    let adm = w.country("FRA").unwrap().monarch_power.adm;
    let q = order(&w, true);
    w.execute(q.clone(), d).unwrap();
    assert!(w.execute(q, d).is_err());
    assert_eq!(w.country("FRA").unwrap().monarch_power.adm, adm - 50);
    assert_eq!(
        w.province_annual_tax(1).unwrap() - plain.province_annual_tax(1).unwrap(),
        Money::from(4)
    );
    let mut sim = Simulation::new(d);
    let mut restored = SavedGame::capture(&w, &sim, "FRA")
        .restore(g.state())
        .unwrap();
    restored
        .simulation
        .advance_days(&mut restored.world, 20, Some("FRA"));
    sim.advance_days(&mut w, 20, Some("FRA"));
    Simulation::new(d).advance_days(&mut plain, 20, Some("FRA"));
    let treasury = |w: &World| w.country("FRA").unwrap().finances.treasury();
    assert_eq!(treasury(&w), treasury(&restored.world));
    assert!(treasury(&w) > treasury(&plain));
    w.execute(order(&w, false), sim.clock().date()).unwrap();
    assert_eq!(w.province_annual_tax(1), plain.province_annual_tax(1));
}

#[test]
#[ignore = "requires EU4_GAME_DIR with 1.37.5 and Leviathan"]
fn infrastructure_real() {
    use augustus_eu4::assets::{
        dlc::{RulesPreset, assemble_rules},
        mods::ModCatalog,
    };
    let root = std::path::PathBuf::from(std::env::var_os("EU4_GAME_DIR").unwrap());
    let mut selection = RulesPreset::Base1375Free.selection();
    selection
        .dlcs
        .push("dlc/dlc106_leviathan/dlc106.zip".into());
    let rules = assemble_rules(&root, &ModCatalog::default(), selection).unwrap();
    let (extra, _temp) = layer(
        "funds",
        &[(
            "decisions/site.txt",
            "country_decisions = { fund = { potential = { tag = FRA } effect = { add_adm_power = 200 add_treasury = 5000 } ai_will_do = { factor = 0 } } }",
        )],
    );
    let stack = ContentStack::from_layers([rules.stack.layers(), &[extra]].concat());
    let g = opening(&stack).unwrap();
    let mut records = scan::scan(&stack).unwrap();
    records.retain(|b| b.name == "expanded_infrastructure");
    let d = g.start_date();
    let mut w = g.into_world();
    let r = w.economy_rules().infrastructure.as_ref().unwrap();
    assert_eq!(r.effects.len(), 20, "{:?}", r.effects);
    assert_eq!((r.development_per_level.get(), r.adm_cost), (15, 50));
    fund(&mut w, d);
    let id = w.country("FRA").unwrap().capital.unwrap();
    let q = w.quote_infrastructure("FRA", id, true).unwrap();
    let slots = w.province_building_slot_capacity(id).unwrap();
    let a = w.administration_assessment("FRA").unwrap().provinces[&id].clone();
    let base = w.province_annual_tax(id).unwrap();
    assert_eq!(w.province_manufactory_capacity(id), Some(1));
    w.execute(
        Command::ChangeInfrastructure {
            country: "FRA".into(),
            expected: q.clone(),
        },
        d,
    )
    .unwrap();
    let check = |world: &World, expanded: bool| {
        for (&key, &value) in &world
            .economy_rules()
            .infrastructure
            .as_ref()
            .unwrap()
            .effects
        {
            let summary = world.province_modifier_breakdown(id, key).unwrap();
            let mut rows = summary
                .entries
                .iter()
                .filter(|e| matches!(e.source, ModifierSource::Infrastructure { levels: 1 }));
            assert_eq!(
                rows.next().map(|e| e.value),
                expanded.then_some(value),
                "{key:?}"
            );
            assert!(rows.next().is_none());
        }
    };
    check(&w, true);
    let rows = audit::report_at(&records, Some(&w), Some(d));
    let effects = rows
        .iter()
        .flat_map(|row| row["fields"].as_array().unwrap())
        .filter(|v| v["trace"]["assembly"] == "一致")
        .collect::<Vec<_>>();
    assert_eq!(effects.len(), 20);
    for row in effects {
        let trace = &row["trace"];
        assert_eq!(trace["sample"]["province"], id, "{row}");
        assert_eq!(trace["sample"]["value"], trace["actual"], "{row}");
        assert_eq!(trace["settlement"], "未执行");
    }
    let b = w.administration_assessment("FRA").unwrap().provinces[&id].clone();
    assert_eq!(b.flat - a.flat, Money::from(15));
    assert_eq!(b.local_permille - a.local_permille, 100);
    assert_eq!(w.province_manufactory_capacity(id), Some(2));
    assert_eq!(w.province_building_slot_capacity(id), Some(slots + 1));
    assert_eq!(w.country("FRA").unwrap().monarch_power.adm, q.adm - q.cost);
    let after = w.province_annual_tax(id).unwrap();
    assert_eq!((id, q.adm, q.cost, slots), (183, 284, 50, 5));
    assert_eq!((base, after), (Money::new(84, 1), Money::new(92, 1)));
    assert_eq!((a.used, b.used), (Money::ZERO, Money::new(173, 1)));
    let downgrade = w.quote_infrastructure("FRA", id, false).unwrap();
    w.execute(
        Command::ChangeInfrastructure {
            country: "FRA".into(),
            expected: downgrade,
        },
        d,
    )
    .unwrap();
    check(&w, false);
    assert_eq!(w.province_annual_tax(id), Some(base));
    assert_eq!(
        w.administration_assessment("FRA").unwrap().provinces[&id].used,
        a.used
    );
    eprintln!(
        "province {id} {q:?}, tax {base} -> {after}, governing {} -> {}, slots {slots}",
        a.used, b.used
    );
}
#[test]
fn infrastructure_seat_and_replay() {
    use augustus_core::{
        EventSink,
        lockstep::{Host, Proposal, Seat},
        sync::{SeatFrame, SeatSyncTarget},
    };
    let g = game("local_tax_modifier = 0.25");
    let date = g.start_date();
    let mut w = g.state().clone();
    fund(&mut w, date);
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
    let mut sim = Simulation::new(date);
    let (mut replica, mut clock, mut reader) = host
        .checkpoint(&w, &sim)
        .unwrap()
        .restore(g.state(), 8)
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
    w.take_change_log();
    let q = order(&w, true);
    let propose = |sequence| Proposal {
        generation: 1,
        seat: 1,
        sequence,
        command: q.clone(),
    };
    assert!(host.submit(2, propose(1)).is_err());
    host.submit(1, propose(1)).unwrap();
    assert!(host.submit(1, propose(1)).is_err());
    host.submit(1, propose(2)).unwrap();
    let (sealed, report) = host
        .seal(
            &mut w,
            &mut sim,
            vec![],
            false,
            &mut EventSink::for_commit(),
        )
        .unwrap();
    assert!(report.receipts[0].result.is_ok());
    assert!(report.receipts[1].result.is_err());
    reader.insert(sealed).unwrap();
    assert_eq!(
        reader
            .apply_next(&mut replica, &mut clock, &mut EventSink::for_commit())
            .unwrap(),
        Some(report)
    );
    let delta = w.extract_seat_delta(&mut cursor, frame(), w.change_log(), None);
    view.apply_authoritative_patch(g.state(), &delta).unwrap();
    let (resumed, _, _) = host
        .checkpoint(&w, &sim)
        .unwrap()
        .restore(g.state(), 8)
        .unwrap();
    for other in [&replica, &resumed, &view] {
        assert_eq!(other.infrastructure("FRA", 1), w.infrastructure("FRA", 1));
        assert_eq!(
            other.country("FRA").unwrap().monarch_power,
            w.country("FRA").unwrap().monarch_power
        );
    }
    let sight_change = |state| augustus_core::SightDelta {
        revision: 1,
        changes: vec![(1, state)],
        discovered: vec![],
    };
    let mut slow = w
        .extract_seat_baseline(SeatSyncTarget::Country("FRA".into()), &sight, frame())
        .1;
    let _ = w.extract_seat_delta(&mut slow, frame(), w.change_log(), Some(&sight_change(0)));
    let mut moved = w.clone();
    moved.take_change_log();
    decision(&mut moved, date, "cede");
    let rediscovered = moved.extract_seat_delta(
        &mut slow,
        frame(),
        moved.change_log(),
        Some(&sight_change(1)),
    );
    assert_eq!(rediscovered.provinces[&1].infrastructure, Some(None));
    let loss = moved.extract_seat_delta(&mut cursor, frame(), moved.change_log(), None);
    assert_eq!(loss.provinces[&1].infrastructure, Some(None));
    assert_eq!(
        base.initial.extensions().unwrap().state_land[&1],
        Some(true)
    );
    assert_eq!(loss.extensions().unwrap().state_land[&1], None);
    view.apply_authoritative_patch(g.state(), &loss).unwrap();
    assert_eq!(view.infrastructure("ENG", 1), None);
    let (other, _) =
        moved.extract_seat_baseline(SeatSyncTarget::Country("ENG".into()), &sight, frame());
    view.apply_authoritative_baseline(g.state(), &other)
        .unwrap();
    assert_eq!(view.infrastructure("ENG", 1).unwrap().levels, 1);
    let (hidden, _) =
        moved.extract_seat_baseline(SeatSyncTarget::Country("ENG".into()), &[0; 7], frame());
    assert!(!hidden.initial.provinces.contains_key(&1));
    for target in [
        SeatSyncTarget::Observer {
            focus: Some("FRA".into()),
        },
        SeatSyncTarget::Country("ENG".into()),
    ] {
        let (b, _) = w.extract_seat_baseline(target, &sight, frame());
        assert_eq!(b.initial.provinces[&1].infrastructure, None);
        view.apply_authoritative_baseline(g.state(), &b).unwrap();
        assert_eq!(view.infrastructure("FRA", 1), None);
    }
    let mut bad = serde_json::to_value(SavedGame::capture(&w, &sim, "FRA")).unwrap();
    assert!(
        serde_json::to_value(SavedGame::capture(g.state(), &sim, "FRA"))
            .unwrap()
            .get("infrastructure_payments")
            .is_none()
    );
    let mut corrupt = bad.clone();
    corrupt["infrastructure_payments"]["1"]["charges"][0]["paid"] = serde_json::json!(49);
    assert!(
        serde_json::from_value::<SavedGame>(corrupt)
            .unwrap()
            .restore(g.state())
            .is_err()
    );
    let mut missing = bad.clone();
    missing
        .as_object_mut()
        .unwrap()
        .remove("infrastructure_payments");
    assert!(
        serde_json::from_value::<SavedGame>(missing)
            .unwrap()
            .restore(g.state())
            .is_err()
    );
    bad["provinces"]["1"]["infrastructure"]["levels"] = serde_json::json!(2);
    assert!(
        serde_json::from_value::<SavedGame>(bad)
            .unwrap()
            .restore(g.state())
            .is_err()
    );
}

fn decision(w: &mut World, d: GameDate, name: &str) {
    w.execute(
        Command::EnactDecision {
            country: "FRA".into(),
            decision_id: name.into(),
        },
        d,
    )
    .unwrap();
}

#[test]
fn infrastructure_limits_transfer_and_budget() {
    let g = game("local_tax_modifier = 0.2");
    let d = g.start_date();
    let mut w = g.state().clone();
    assert!(w.quote_infrastructure("ENG", 1, true).is_err());
    assert!(w.quote_infrastructure("FRA", 1, false).is_err());
    assert!(w.ai_infrastructure("FRA", &[]).is_none());
    let mut rules = w.economy_rules().clone();
    rules.infrastructure.as_mut().unwrap().adm_cost = 1000;
    let poor = w.clone().with_economy_rules(rules);
    assert_eq!(
        poor.quote_infrastructure("FRA", 1, true)
            .unwrap_err()
            .error_code(),
        "infrastructure.adm"
    );
    fund(&mut w, d);
    let adm = w.country("FRA").unwrap().monarch_power.adm;
    decision(&mut w, d, "shrink");
    let q = w.quote_infrastructure("FRA", 1, true).unwrap();
    assert_eq!(q.development, 15);
    decision(&mut w, d, "lose");
    assert!(w.quote_infrastructure("FRA", 1, true).is_err());
    let mut w = g.state().clone();
    fund(&mut w, d);
    decision(&mut w, d, "grow");
    let q = order(&w, true);
    w.execute(q.clone(), d).unwrap();
    assert!(w.execute(q, d).is_err());
    let q = w.quote_infrastructure("FRA", 1, true).unwrap();
    assert_eq!((q.development, q.before.levels), (30, 1));
    w.execute(order(&w, true), d).unwrap();
    assert_eq!(w.country("FRA").unwrap().monarch_power.adm, adm - 100);
    assert_eq!(w.effective_infrastructure("FRA", 1), Some(2));
    assert_eq!(w.province_annual_tax(1), Some(Money::new(266, 1)));
    decision(&mut w, d, "lose");
    assert_eq!(w.effective_infrastructure("FRA", 1), Some(1));
    assert_eq!(w.province_annual_tax(1), Some(Money::new(216, 1)));
    let mut moved = w.clone();
    decision(&mut moved, d, "cede");
    assert_eq!(moved.infrastructure("FRA", 1), None);
    assert_eq!(moved.infrastructure("ENG", 1).unwrap().levels, 2);
    for _ in 0..2 {
        w.execute(order(&w, false), d).unwrap();
    }
    assert_eq!(w.country("FRA").unwrap().monarch_power.adm, adm - 100);
    decision(&mut w, d, "store");
    assert!(w.ai_infrastructure("FRA", &["FRA"]).is_none());
    let cmd = w.ai_infrastructure("FRA", &[]).unwrap();
    let before = w.country("FRA").unwrap().monarch_power.adm;
    w.execute(cmd, d).unwrap();
    assert_eq!(w.country("FRA").unwrap().monarch_power.adm, before - 50);
}

#[test]
fn infrastructure_factories_costs_and_refunds() {
    let g = game(
        "allowed_num_of_buildings = 1 allowed_num_of_manufactories = 1 local_build_cost = -0.20 local_build_time = -0.25 local_great_project_upgrade_cost = -0.1",
    );
    let mut w = g.state().clone();
    let d = g.start_date();
    fund(&mut w, d);
    let cash = |w: &World| w.country("FRA").unwrap().finances.treasury();
    let old = w.quote_construction("FRA", 1, "mill", d).unwrap();
    assert_eq!(old.cost, Money::from(100));
    let project = |w: &World| w.quote_great_project("FRA", 1, "archive", d).unwrap();
    assert_eq!(project(&w).0, Money::from(100));
    let slots = w.province_building_slot_capacity(1).unwrap();
    w.execute(order(&w, true), d).unwrap();
    assert_eq!(slots, 3);
    assert_eq!(w.province_building_slot_capacity(1), Some(slots + 1));
    assert_eq!(w.province_manufactory_capacity(1), Some(2));
    assert!(w.quote_construction("FRA", 1, "kiln", d).is_err());
    let new = w.quote_construction("FRA", 1, "mill", d).unwrap();
    assert_eq!(new.cost, Money::from(80));
    assert_eq!(d.days_until(old.completes_on), 365);
    assert_eq!(d.days_until(new.completes_on), 274);
    let start = cash(&w);
    w.start_construction("FRA", 1, "mill", d).unwrap();
    assert_eq!(cash(&w), start - new.cost);
    let mut cancelled = w.clone();
    let refund = cancelled
        .quote_cancel_construction("FRA", 1, "mill", d)
        .unwrap();
    cancelled.execute(order(&cancelled, false), d).unwrap();
    cancelled
        .cancel_construction("FRA", 1, "mill", 1, refund, d)
        .unwrap();
    assert_eq!(cash(&cancelled), start - new.cost + refund.money);
    assert_eq!(project(&w).0, Money::from(90));
    w.upgrade_great_project("FRA", 1, "archive", d).unwrap();
    assert_eq!(cash(&w), start - Money::from(170));
    let mut sim = Simulation::new(d);
    sim.advance_days(&mut w, d.days_until(new.completes_on) as u32, Some("FRA"));
    assert!(w.province(1).unwrap().buildings.contains("mill"));
    assert_eq!(
        w.province(1).unwrap().great_projects["archive"].tier,
        Some(1)
    );
    let date = sim.clock().date();
    w.quote_construction("FRA", 1, "forge", date).unwrap();
    w.execute(order(&w, false), date).unwrap();
    assert!(matches!(
        w.quote_construction("FRA", 1, "forge", date),
        Err(augustus_core::ConstructionError::NoBuildingSlots)
    ));
}

#[test]
fn infrastructure_output_and_units() {
    use augustus_core::{DevelopmentKind, UnitKind};
    let g = game(
        "local_tax_modifier = 0.125 trade_goods_size_modifier = 0.25 local_production_efficiency = 0.20 local_manpower_modifier = 0.20 province_trade_power_modifier = 0.25 local_development_cost = -0.20 local_autonomy = -0.005 local_governing_cost = 0.10 local_governing_cost_increase = 15 regiment_recruit_speed = -0.25",
    );
    let d = g.start_date();
    let mut w = g.state().clone();
    fund(&mut w, d);
    let base = w.clone();
    let stats = |w: &World| {
        (
            w.province_annual_tax(1).unwrap(),
            w.province_goods_output(1).unwrap().0,
            w.province_annual_production(1).unwrap(),
            w.province_manpower(1).unwrap(),
            w.province_trade_power(1).unwrap().before_mercantilism,
            w.quote_develop_province("FRA", 1, DevelopmentKind::Tax)
                .unwrap(),
            w.quote_recruitment("FRA", 1, UnitKind::Infantry, d)
                .unwrap()
                .completes_on,
            w.administration_assessment("FRA").unwrap().provinces[&1].used,
        )
    };
    let old = stats(&w);
    w.execute(order(&w, true), d).unwrap();
    let new = stats(&w);
    eprintln!("output {old:?} -> {new:?}");
    assert_eq!(new.0 - old.0, Money::ONE);
    assert_eq!(new.1, old.1 * Money::new(125, 2));
    assert!(old.2 > Money::ZERO && new.2 > old.2 * Money::new(125, 2));
    assert!(new.3 > old.3 && new.4 > old.4 && new.5 < old.5 && new.6 < old.6);
    assert_eq!(new.7 - old.7, Money::new(169, 1));
    let without = |key| {
        let mut rules = w.economy_rules().clone();
        rules
            .infrastructure
            .as_mut()
            .unwrap()
            .effects
            .remove(&key)
            .unwrap();
        stats(&w.clone().with_economy_rules(rules))
    };
    let goods_only = without(ModifierKey::LocalProductionEfficiency);
    assert_eq!(goods_only.1, new.1);
    assert_eq!(goods_only.2, Money::from(3));
    assert_eq!(
        without(ModifierKey::LocalGoverningCost).7,
        old.7 + Money::from(15)
    );
    assert_eq!(
        without(ModifierKey::LocalGoverningCostIncrease).7,
        old.7 + Money::new(19, 1)
    );
    let mut recruit = w.clone();
    recruit
        .start_recruitment("FRA", 1, UnitKind::Infantry, d)
        .unwrap();
    recruit.execute(order(&recruit, false), d).unwrap();
    assert_eq!(recruit.recruitment(1).unwrap().completes_on, new.6);
    let mut plain = base.clone();
    let mut expanded = w.clone();
    for t in [&mut plain, &mut expanded] {
        decision(t, d, "drift");
        Simulation::new(d).advance_days(t, 20, Some("FRA"));
    }
    assert_eq!(
        plain.province(1).unwrap().local_autonomy_milli
            - expanded.province(1).unwrap().local_autonomy_milli,
        5
    );
    let mut paid = w.clone();
    let before = paid.country("FRA").unwrap().monarch_power.adm;
    paid.execute(
        Command::DevelopProvince {
            country: "FRA".into(),
            province: 1,
            kind: DevelopmentKind::Tax,
        },
        d,
    )
    .unwrap();
    assert_eq!(
        before - paid.country("FRA").unwrap().monarch_power.adm,
        new.5
    );
    w.execute(order(&w, false), d).unwrap();
    assert_eq!(stats(&w), old);
}

#[test]
fn infrastructure_port() {
    use augustus_core::{NavalRules, ShipDefinition, ShipKind};
    let g =
        game("ship_recruit_speed = -0.25 local_sailors_modifier = 0.10 local_ship_repair = 0.20");
    let kind = ShipKind::Light;
    let model = ShipDefinition {
        id: "skiff".into(),
        kind,
        dip_tech: 0,
        cost: Money::from(10),
        days: 40,
        sailors: 10,
        speed: Money::ONE,
        annual_maintenance: Money::ONE,
        hull: 10,
        cannons: 1,
        trade_power: Money::ONE,
    };
    let initial = g.state().clone().with_naval_rules(NavalRules {
        ports: [(1, 6)].into(),
        ships: [(model.id.clone(), model)].into(),
        sailors_per_development: 10,
        recovery_months: 12,
        ..Default::default()
    });
    let mut w = initial.clone();
    let d = g.start_date();
    fund(&mut w, d);
    let before = w.sailors("FRA");
    let ship = |w: &World| w.quote_ship("FRA", 1, kind, d).unwrap();
    let old = ship(&w);
    w.execute(order(&w, true), d).unwrap();
    let new = ship(&w);
    assert_eq!(w.sailors("FRA"), (before.0, before.1 + 19));
    assert_eq!(new.task.completes_on.days_until(old.task.completes_on), 10);
    w.execute(
        Command::BuildShip {
            country: "FRA".into(),
            province: 1,
            kind,
        },
        d,
    )
    .unwrap();
    assert_eq!(w.sailors("FRA").0, before.0 - new.sailors);
    let mut sim = Simulation::new(d);
    sim.advance_days(&mut w, 30, Some("FRA"));
    let (&id, fleet) = w.fleets().iter().find(|(_, f)| f.province == 1).unwrap();
    let ship = *fleet.ships.keys().next().unwrap();
    let mut save = serde_json::to_value(SavedGame::capture(&w, &sim, "FRA")).unwrap();
    save["naval"]["fleets"][id.to_string()]["condition"][ship.to_string()] =
        serde_json::json!({"hull":500,"morale":1000});
    let damaged = serde_json::from_value::<SavedGame>(save)
        .unwrap()
        .restore(&initial)
        .unwrap();
    let mut plain = damaged.world.clone();
    let mut plus = damaged.world;
    plain
        .execute(order(&plain, false), sim.clock().date())
        .unwrap();
    for t in [&mut plain, &mut plus] {
        sim.clone().advance_days(t, 1, Some("FRA"));
    }
    assert_eq!(plain.fleets()[&id].condition[&ship].hull, 530);
    assert_eq!(plus.fleets()[&id].condition[&ship].hull, 536);
}

#[test]
fn infrastructure_fort() {
    let g = game("local_defensiveness = 0.2 garrison_growth = 0.05");
    let d = g.start_date();
    let mut plain = g.state().clone();
    fund(&mut plain, d);
    assert_eq!(plain.province_fort_level(3), 2);
    let mut plus = plain.clone();
    plus.execute(
        Command::ChangeInfrastructure {
            country: "FRA".into(),
            expected: plus.quote_infrastructure("FRA", 3, true).unwrap(),
        },
        d,
    )
    .unwrap();
    assert_eq!(plain.garrison_growth_rate(3), Some(Money::new(10, 2)));
    assert_eq!(plus.garrison_growth_rate(3), Some(Money::new(15, 2)));
    let mut reduced = plus.clone();
    reduced
        .execute(
            Command::ChangeInfrastructure {
                country: "FRA".into(),
                expected: reduced.quote_infrastructure("FRA", 3, false).unwrap(),
            },
            d,
        )
        .unwrap();
    assert_eq!(
        reduced.garrison_growth_rate(3),
        plain.garrison_growth_rate(3)
    );
    let mut results = vec![];
    for mut w in [plain, plus] {
        let mut recovery = w.clone();
        recovery.set_fort_mothballed(3, true).unwrap();
        recovery.set_fort_mothballed(3, false).unwrap();
        Simulation::new(d).advance_days(&mut recovery, 20, Some("FRA"));
        decision(&mut w, d, "frontier");
        w.declare_war("FRA", "ENG", d).unwrap();
        let army = w
            .armies()
            .values()
            .find(|a| a.country == "FRA")
            .unwrap()
            .id();
        let days = w
            .quote_movement("FRA", army, 3, d)
            .unwrap()
            .days_remaining(d);
        w.move_army("FRA", army, 3, d).unwrap();
        Simulation::new(d).advance_days(&mut w, days, Some("FRA"));
        assert!(
            w.province_siege(3).is_some(),
            "army {} at {} fort {:?} needed {:?}",
            w.armies()[&army].regiments.len(),
            w.armies()[&army].province,
            w.province_garrison(3),
            w.siege_required_men(3)
        );
        results.push((
            recovery.province_garrison(3).unwrap(),
            w.siege_phase_days(3),
        ));
    }
    eprintln!("fort {results:?}");
    assert_eq!((results[0].0, results[1].0), (200, 300));
    assert_eq!(results[1].1 - results[0].1, 6);
}

#[test]
fn infrastructure_cli_and_layers() {
    use augustus_core::debug::protocol::{SessionEvents, SessionRead};
    let g = game("local_tax_modifier = 0 local_build_cost = -0.1");
    let d = g.start_date();
    let mut w = g.state().clone();
    let sim = Simulation::new(d);
    fund(&mut w, d);
    let rows = |w: &World| {
        SessionRead {
            world: w,
            simulation: &sim,
            player: Some("FRA"),
            events: None,
            status: serde_json::Value::Null,
            country_name: &str::to_owned,
            province_name: &|n| n.to_string(),
        }
        .legal("province:1", &Default::default())
        .unwrap()
    };
    let args = |w: &World, expand: bool| {
        rows(w)["actions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| {
                r["kind"] == "change_infrastructure"
                    && r["expand"] == expand
                    && r["available"] == true
            })
            .unwrap()["args"]
            .as_object()
            .unwrap()
            .clone()
    };
    let mut stream = SessionEvents::default();
    let mut send = |w: &mut World, a: &serde_json::Map<_, _>| {
        stream.execute(w, &sim, Some("FRA"), "change_infrastructure", a)
    };
    let mut first = args(&w, true);
    let mut forged = first.clone();
    forged.get_mut("expected").unwrap()["cost"] = serde_json::json!(0);
    assert!(send(&mut w, &forged).is_err());
    send(&mut w, &first).unwrap();
    assert_eq!(w.province_annual_tax(1), g.state().province_annual_tax(1));
    let remove = args(&w, false);
    send(&mut w, &remove).unwrap();
    let json = serde_json::to_vec(&SavedGame::capture(&w, &sim, "FRA")).unwrap();
    let row = &serde_json::from_slice::<serde_json::Value>(&json).unwrap()["infrastructure_payments"]
        ["1"];
    assert_eq!(row, &serde_json::json!({"revision":2,"charges":[]}));
    w = serde_json::from_slice::<SavedGame>(&json)
        .unwrap()
        .restore(g.state())
        .unwrap()
        .world;
    assert_eq!(w.infrastructure("FRA", 1).unwrap().revision, 2);
    let again = args(&w, true);
    first.get_mut("expected").unwrap()["adm"] = again["expected"]["adm"].clone();
    assert!(send(&mut w, &first).is_err());
    send(&mut w, &again).unwrap();
    assert_eq!(w.infrastructure("FRA", 1).unwrap().revision, 3);
    assert!(
        game("unrelated = 0.1")
            .state()
            .economy_rules()
            .infrastructure
            .is_none()
    );
    let (mut overlay, _dir) = layer(
        "Leviathan",
        &[
            (
                "common/static_modifiers/z.txt",
                "expanded_infrastructure = { local_tax_modifier = 1 }",
            ),
            (
                "common/defines/z.lua",
                "NDefines.NCountry.EXPAND_INFRASTRUCTURE_DEV_LIMIT = 10",
            ),
        ],
    );
    let (mut complete, _other) = layer(
        "pricing",
        &[(
            "common/defines/zz.lua",
            "NDefines.NGovernment = { EXPAND_INFRASTRUCTURE_ADM_COST = 0 }",
        )],
    );
    for kind in [LayerKind::Mod, LayerKind::Dlc] {
        overlay.kind = kind;
        complete.kind = kind;
        let loaded = opening(&stack(&[overlay.clone(), complete.clone()])).unwrap();
        if kind == LayerKind::Dlc {
            let mut free = loaded.state().clone();
            let quote = free.quote_infrastructure("FRA", 1, true).unwrap();
            assert_eq!((quote.limit, quote.cost), (1, 0));
            let before = quote.adm;
            free.execute(order(&free, true), d).unwrap();
            assert_eq!(free.country("FRA").unwrap().monarch_power.adm, before);
        } else {
            assert!(loaded.state().economy_rules().infrastructure.is_none());
        }

        assert!(
            opening(&stack(&[overlay.clone()]))
                .unwrap()
                .state()
                .economy_rules()
                .infrastructure
                .is_none()
        );
    }
}

#[test]
fn traces_distinguish_built_effective_and_removed_levels() {
    let fields = "local_tax_modifier = 0.1 garrison_growth = 0.05";
    let g = game(fields);
    let d = g.start_date();
    let mut w = g.into_world();
    let (layer, _dir) = layer(
        "observed",
        &[(
            "common/static_modifiers/current.txt",
            &format!("expanded_infrastructure = {{ {fields} }}"),
        )],
    );
    let blocks = scan::scan(&stack(&[layer])).unwrap();
    let check = |w: &World, built: u32, effective: u32| {
        let rows = audit::report_at(&blocks, Some(w), Some(d));
        let block = rows.iter().find(|b| b["layer_id"] == "observed").unwrap();
        for (f, n) in block["fields"].as_array().unwrap().iter().zip([100, 50]) {
            let t = &f["trace"];
            assert_eq!(t["site"]["built"], built, "{t}");
            assert_eq!(t["site"]["effective"], effective, "{t}");
            assert_eq!(t["assembly"], "一致");
            assert_eq!(t["actual"]["permille"], n);
            if effective == 0 {
                assert!(t["sample"].is_null());
            } else {
                assert_eq!(t["sample"]["value"]["permille"], n * effective);
            }
            assert_eq!(t["settlement"], "未执行");
        }
    };
    fund(&mut w, d);
    decision(&mut w, d, "grow");
    check(&w, 0, 0);
    for i in 1..=2 {
        w.execute(order(&w, true), d).unwrap();
        check(&w, i, i);
    }
    decision(&mut w, d, "lose");
    check(&w, 2, 1);
    decision(&mut w, d, "grow");
    check(&w, 2, 2);
    for i in (0..=1).rev() {
        w.execute(order(&w, false), d).unwrap();
        check(&w, i, i);
    }
}
