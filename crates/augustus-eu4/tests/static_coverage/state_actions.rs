// SPDX-License-Identifier: GPL-3.0-only
use super::*;
use augustus_core::{
    Centralization, Command, GameDate, SavedGame, Simulation,
    StateAction::{self, *},
    World,
};
use serde_json::json;
use std::sync::LazyLock;

static SCENARIO: LazyLock<OpeningWorld> = LazyLock::new(scenario);

fn scenario() -> OpeningWorld {
    let (mut land,_files)=layer("Leviathan",&[
        linked_policy::TERMS,
        ("common/defines/temple.lua","NDefines.NReligion.INITIAL_ISOLATIONISM = 0"),
        ("common/isolationism/temple.txt","local_trade={isolation_value=0 modifier={promote_culture_cost=-0.2}} other={isolation_value=1 modifier={culture_conversion_cost=-0.15}} gardens={isolation_value=2 modifier={global_prosperity_growth=0.5}}"),
        ("decisions/temple.txt","country_decisions={
            temple_start={ effect={change_religion=temple add_dip_power=500} ai_will_do={factor=0} }
            temple_next={ effect={add_isolationism=1} ai_will_do={factor=0} }
        }"),
        ("common/policies/terms.txt","budget = { monarch_power = ADM potential = { always = yes } allow = { always = yes } state_maintenance_modifier = -0.2 effect = {} removed_effect = {} ai_will_do = { factor = 0 } }"),
        ("map/area.txt","delta = { 1 3 } island = { 2 } coast = { 4 5 6 }"),
        ("common/governments/council.txt","monarchy = { basic_reform = seal } republic = { basic_reform = council }"),
        ("common/government_reforms/council.txt","seal = { basic_reform = yes monarchy = yes has_pashas = yes } council = { basic_reform = yes republic = yes has_pashas = no }"),
        ("common/religions/temple.txt","sun = { temple = { icon = 3 uses_isolationism = yes } day = { icon = 1 color = { 1 2 3 } } } moon = { night = { icon = 2 color = { 2 3 4 } } }"),
        ("history/countries/FRA - Fen.txt","capital = 2 technology_group = belt government = monarchy religion = day"),
        ("history/provinces/1 - Dawn.txt","owner = FRA controller = FRA add_core = FRA base_tax = 8 base_production = 6 base_manpower = 5 trade_goods = reed religion = night culture = creek"),
        ("history/provinces/3 - Gale.txt","owner = FRA controller = FRA add_core = FRA base_tax = 9 base_production = 6 base_manpower = 5 trade_goods = reed religion = day"),
        ("common/defines/sites.lua","NDefines.NGovernment = { GOVERNMENT_REFORM_COST_CENTRALIZE_STATE = 12.5, CENTRALIZE_STATE_ADM_COST = 37, CENTRALIZE_STATE_STATE_COST_LIMIT = 25, CENTRALIZE_STATE_YEARS = 1, EXPAND_INFRASTRUCTURE_ADM_COST = 20 }
        NDefines.NCountry.EXPAND_INFRASTRUCTURE_DEV_LIMIT = 15
        NDefines.NCountry.STATE_MAINTENANCE_DEV_FACTOR = 0.1"),
        ("common/static_modifiers/sites.txt","base_values = { governing_capacity = 1 tolerance_of_heathens_capacity = 3 }
        unrest = { local_tax_modifier = -0.04 regiment_recruit_speed = 0.1 ship_recruit_speed = 0.1 }
        centralize_state = { statewide_governing_cost = -0.3 local_prosperity_growth = 0.42 local_state_maintenance_modifier = -0.15 }
        expanded_infrastructure = { local_governing_cost_increase = 6 local_governing_cost = 0.1 }
        pasha_state = { local_governing_cost = -0.1 min_local_autonomy = 17 local_state_maintenance_modifier = -0.25 local_autonomy = -0.12 local_tolerance_of_heathens = 8 }"),
        ("common/event_modifiers/sites.txt","transition = { local_unrest = 2.75 }"),
        ("common/scripted_effects/sites.txt","add_or_extend_province_modifier_effect = {
            if = { limit = { has_province_modifier = $WHO$ } extend_province_modifier = { name = $WHO$ duration = $DAYS$ } }
            else = { add_province_modifier = { name = $WHO$ duration = $DAYS$ } }
        }"),
        ("common/on_actions/sites.txt","on_remove_pasha = {
            hidden_effect = { owner = { save_event_target_as = incumbent } }
            area = { limit = { owned_by = event_target:incumbent }
                add_or_extend_province_modifier_effect = { WHO = transition DAYS = 24 }
            }
        }"),
        ("decisions/sites.txt","country_decisions = {
            elect = { ai_will_do = { factor = 0 } effect = { change_government = republic } }
            crown = { ai_will_do = { factor = 0 } effect = { change_government = monarchy } }
            fund = { ai_will_do = { factor = 0 } effect = { add_adm_power = 1000 change_government_reform_progress = 40 add_treasury = 500 } }
            drift = { ai_will_do = { factor = 0 } effect = { 1 = { add_local_autonomy = 50 } } }
            move = { ai_will_do = { factor = 0 } effect = { set_capital = 1 } }
            cede = { ai_will_do = { factor = 0 } effect = { 1 = { cede_province = ENG } } }
        }")
    ]);
    let (mut sky, _sky) = layer("Mandate of Heaven", &[]);
    land.kind = LayerKind::Dlc;
    sky.kind = LayerKind::Dlc;
    opening(&stack(&[land, sky])).unwrap()
}

fn act(w: &mut World, d: GameDate, decision: &str) {
    w.execute(
        Command::EnactDecision {
            country: "FRA".into(),
            decision_id: decision.into(),
        },
        d,
    )
    .unwrap();
}
fn order(w: &World, d: GameDate, action: StateAction) -> Command {
    Command::StateAction {
        country: "FRA".into(),
        expected: w.quote_state_action("FRA", "delta", action, d).unwrap(),
    }
}
fn switch(w: &mut World, d: GameDate, state: bool) {
    w.execute(
        Command::SetAreaStatus {
            country: "FRA".into(),
            expected: w.quote_area_status("FRA", "delta", state, d).unwrap(),
        },
        d,
    )
    .unwrap();
}
fn load(g: &OpeningWorld, w: &World, s: &Simulation) -> World {
    use augustus_core::{SAVE_SCHEMA_VERSION, SaveCodec, SaveEnvelope};
    let data = SaveCodec::encode_json(&SaveEnvelope {
        rules_selection: w.rules_selection().clone(),
        schema_version: SAVE_SCHEMA_VERSION,
        module_id: "eu4".into(),
        content_root: "eu4".into(),
        opening_date: g.start_date(),
        debug_tainted: false,
        game: SavedGame::capture(w, s, "FRA"),
    })
    .unwrap();
    SaveCodec::decode_current_json(&data)
        .unwrap()
        .game
        .restore(g.state())
        .unwrap()
        .world
}
fn used(w: &World) -> Money {
    w.administration_assessment("FRA").unwrap().areas["delta"]
}
fn bill(w: &World) -> Money {
    w.monthly_state_maintenance("FRA").unwrap()
}
fn cash(w: &World) -> Money {
    w.country("FRA").unwrap().finances.treasury()
}

#[test]
fn construction_and_payment() {
    let g = &SCENARIO;
    let d = g.start_date();
    let mut w = g.state().clone();
    assert!(w.quote_state_action("FRA", "delta", Centralize, d).is_err());
    act(&mut w, d, "fund");
    let mut sim = Simulation::new(d);
    let mut plain = w.clone();
    assert!(
        w.quote_state_action("FRA", "island", Centralize, d)
            .is_err()
    );
    let mut ai = w.clone();
    let mut ai_sim = Simulation::new(d);
    ai_sim.advance_days(&mut ai, 20, Some("ENG"));
    assert!(matches!(
        ai.state_actions("FRA", "delta"),
        Some((Centralization::Building { .. }, false))
    ));
    let cmd = order(&w, d, Centralize);
    assert_eq!(w.ai_centralize_state("FRA", d, &[]), Some(cmd.clone()));
    assert!(w.ai_centralize_state("FRA", d, &["FRA"]).is_none());
    w.execute(cmd.clone(), d).unwrap();
    assert!(w.execute(cmd, d).is_err());
    let c = w.country("FRA").unwrap();
    let before = plain.country("FRA").unwrap();
    assert_eq!(before.monarch_power.adm - c.monarch_power.adm, 37);
    assert_eq!(
        before.reform_progress_milli - c.reform_progress_milli,
        12500
    );
    assert_eq!(used(&w), used(&plain));
    let finish = d.checked_add_months(12).unwrap();
    assert_eq!(
        w.state_actions("FRA", "delta"),
        Some((
            Centralization::Building {
                previous: 0,
                province: 3,
                started: d,
                finishes: finish
            },
            false
        ))
    );
    let mut bad = serde_json::to_value(SavedGame::capture(&w, &sim, "FRA")).unwrap();
    let state = &mut bad["land_conditions"]["states"]["FRA"]["delta"];
    assert!(serde_json::from_value::<Money>(state.clone()).is_err());
    state["centralization"]["Building"]["province"] = json!(2);
    assert!(
        serde_json::from_value::<SavedGame>(bad)
            .unwrap()
            .restore(g.state())
            .is_err()
    );
    w = load(g, &w, &sim);
    let days = d.days_until(finish) as u32;
    sim.advance_days(&mut w, days - 1, Some("FRA"));
    assert!(matches!(
        w.state_actions("FRA", "delta"),
        Some((Centralization::Building { .. }, _))
    ));
    sim.advance_days(&mut w, 1, Some("FRA"));
    let mut both = w.clone();
    both.execute(order(&both, finish, AssignPasha), finish)
        .unwrap();
    assert_eq!(used(&w) - used(&both), Money::new(39, 1));
    assert_eq!(bill(&w) - bill(&both), Money::new(975, 3));
    both = load(g, &both, &sim);
    both.execute(order(&both, finish, RemovePasha), finish)
        .unwrap();
    assert_eq!((used(&both), bill(&both)), (used(&w), bill(&w)));
    let mut other = Simulation::new(d);
    other.advance_days(&mut plain, days, Some("FRA"));
    w = load(g, &w, &sim);
    assert_eq!(used(&plain) - used(&w), Money::new(117, 1));
    assert_eq!(bill(&plain) - bill(&w), Money::new(585, 3));
    let payment = |w: &World| w.state_maintenance_breakdown("FRA").unwrap().next_payment;
    let diff = payment(&plain) - payment(&w);
    let prior = cash(&w) - cash(&plain);
    sim.advance_days(&mut w, 20, Some("FRA"));
    other.advance_days(&mut plain, 20, Some("FRA"));
    assert_eq!(cash(&w) - cash(&plain) - prior, diff);
    assert!(diff > Money::ZERO);
    assert_eq!(
        w.state_maintenance_breakdown("FRA")
            .unwrap()
            .last_payment
            .unwrap()
            + diff,
        plain
            .state_maintenance_breakdown("FRA")
            .unwrap()
            .last_payment
            .unwrap()
    );
    eprintln!(
        "centralized settlement: payment difference {diff}, usage {}, maintenance {}",
        used(&w),
        bill(&w)
    );
    assert_eq!(
        w.state_prosperity("FRA", "delta").unwrap()
            - plain.state_prosperity("FRA", "delta").unwrap(),
        Money::new(42, 2)
    );
    assert_eq!(
        w.state_prosperity("FRA", "island"),
        plain.state_prosperity("FRA", "island")
    );
    let d = sim.clock().date();
    let mut moved = w.clone();
    act(&mut moved, d, "move");
    assert_eq!(moved.country("FRA").unwrap().capital, Some(1));
    assert!(matches!(
        moved.state_actions("FRA", "delta"),
        Some((Centralization::Complete { .. }, _))
    ));
    act(&mut w, d, "cede");
    assert_eq!(
        load(g, &w, &sim).state_actions("FRA", "delta"),
        Some((Centralization::None, false))
    );
}

#[test]
fn pasha_and_territory() {
    let g = &SCENARIO;
    let mut w = g.state().clone();
    let d = g.start_date();
    let sim = Simulation::new(d);
    act(&mut w, d, "fund");
    let plain = w.clone();
    assert!(
        w.quote_state_action("ENG", "coast", AssignPasha, d)
            .is_err()
    );
    let assign = order(&w, d, AssignPasha);
    w.execute(assign.clone(), d).unwrap();
    w = load(g, &w, &sim);
    assert_eq!(used(&plain) - used(&w), Money::new(39, 1));
    assert_eq!(bill(&plain) - bill(&w), Money::new(975, 3));
    assert_eq!(w.province_effective_autonomy_milli(1), Some(17000));
    assert_eq!(w.province_effective_autonomy_milli(3), Some(17000));
    assert_eq!(w.province_effective_autonomy_milli(2), Some(0));
    assert_eq!(w.province_tolerance(1), Some(Money::from(3)));
    assert_eq!(w.province_tolerance(3), plain.province_tolerance(3));
    assert_ne!(w.province_tolerance(1), plain.province_tolerance(1));
    assert_eq!(
        w.province_modifier_breakdown(1, ModifierKey::ToleranceHeathen)
            .unwrap()
            .flat_total
            - plain
                .province_modifier_breakdown(1, ModifierKey::ToleranceHeathen)
                .unwrap()
                .flat_total,
        Money::from(8)
    );
    let mut high = w.clone();
    act(&mut high, d, "drift");
    let mut low = high.clone();
    low.execute(order(&low, d, RemovePasha), d).unwrap();
    Simulation::new(d).advance_days(&mut high, 20, Some("FRA"));
    Simulation::new(d).advance_days(&mut low, 20, Some("FRA"));
    assert_eq!(
        low.province_effective_autonomy_milli(1).unwrap()
            - high.province_effective_autonomy_milli(1).unwrap(),
        120
    );
    let paid = |w: &World| {
        w.state_maintenance_breakdown("FRA")
            .unwrap()
            .last_payment
            .unwrap()
    };
    assert_eq!(paid(&low) - paid(&high), Money::new(975, 3));
    eprintln!(
        "pasha: usage {} -> {}, maintenance paid {} -> {}, tolerance {:?} -> {:?}",
        used(&plain),
        used(&w),
        paid(&low),
        paid(&high),
        plain.province_tolerance(1),
        w.province_tolerance(1)
    );
    let mut moved = w.clone();
    act(&mut moved, d, "move");
    assert_eq!(moved.province_effective_autonomy_milli(1), Some(0));
    assert_eq!(moved.province_effective_autonomy_milli(3), Some(17000));
    let mut split = w.clone();
    split.execute(order(&split, d, Centralize), d).unwrap();
    act(&mut split, d, "cede");
    assert_eq!(
        split.state_actions("FRA", "delta"),
        Some((Centralization::None, true))
    );
    assert!(
        split
            .quote_state_action("FRA", "delta", Centralize, d)
            .is_err()
    );
    for (id, n) in [(1, 0), (3, -100)] {
        assert_eq!(
            split
                .province_modifier_breakdown(id, ModifierKey::LocalGoverningCost)
                .unwrap()
                .permille_total,
            n
        );
    }
    w.execute(order(&w, d, RemovePasha), d).unwrap();
    assert!(w.execute(assign, d).is_err());
    w = load(g, &w, &sim);
    assert_eq!(
        (used(&w), bill(&w), w.province_tolerance(1)),
        (used(&plain), bill(&plain), plain.province_tolerance(1))
    );
    w.execute(order(&w, d, AssignPasha), d).unwrap();
    w.execute(order(&w, d, Centralize), d).unwrap();
    switch(&mut w, d, false);
    assert!(load(g, &w, &sim).state_actions("FRA", "delta").is_none());
    switch(&mut w, d, true);
    assert_eq!(
        w.state_actions("FRA", "delta"),
        Some((Centralization::None, false))
    );
    let old = used(&w);
    w.execute(
        Command::ChangeInfrastructure {
            country: "FRA".into(),
            expected: w.quote_infrastructure("FRA", 1, true).unwrap(),
        },
        d,
    )
    .unwrap();
    assert_eq!(used(&w) - old, Money::new(79, 1));
    w.execute(order(&w, d, AssignPasha), d).unwrap();
    assert_eq!(w.province_effective_autonomy_milli(1), Some(67000));
    let upgrade = w.quote_upgrade_core("FRA", 1, d).unwrap();
    let days = d.days_until(upgrade.targets[0].completes_on) as u32;
    w.execute(
        Command::UpgradeCore {
            country: "FRA".into(),
            expected: upgrade,
        },
        d,
    )
    .unwrap();
    let mut sim = Simulation::new(d);
    sim.advance_days(&mut w, days, Some("FRA"));
    assert_eq!(w.province_effective_autonomy_milli(1), Some(17000));
    assert_eq!(w.province_effective_autonomy_milli(3), Some(67000));
    assert_eq!(used(&w), used(&load(g, &w, &sim)));
}
#[test]
fn state_action_seat_and_replay() {
    use augustus_core::{
        EventSink,
        lockstep::{Host, Proposal, Seat},
        sync::{SeatFrame, SeatSyncTarget},
    };
    let g = &SCENARIO;
    let date = g.start_date();
    let mut w = g.state().clone();
    act(&mut w, date, "fund");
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
    let q = order(&w, date, AssignPasha);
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
    for other in [&replica, &resumed] {
        assert_eq!(
            other.state_actions("FRA", "delta"),
            Some((Centralization::None, true))
        );
        assert_eq!(used(other), used(&w));
    }
    let summary = view.projected_administration().unwrap();
    assert_eq!(summary.state_maintenance, bill(&w));
    assert_eq!(
        Money::from(summary.used_milli),
        w.administration_assessment("FRA").unwrap().used * Money::from(1000)
    );
    assert!(view.state_actions("FRA", "delta").is_none());
    let command = order(&w, date, RemovePasha);
    for sequence in 3..=4 {
        host.submit(
            1,
            Proposal {
                generation: 1,
                seat: 1,
                sequence,
                command: command.clone(),
            },
        )
        .unwrap();
    }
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
    let (removed, _, _) = host
        .checkpoint(&w, &sim)
        .unwrap()
        .restore(g.state(), 8)
        .unwrap();
    for restored in [&w, &replica, &removed] {
        assert_eq!(transition(restored, 1), date.checked_add_days(24));
        assert_eq!(
            restored.state_actions("FRA", "delta"),
            Some((Centralization::None, false))
        );
    }
}

#[test]
#[ignore = "requires EU4_GAME_DIR with Leviathan and Cradle of Civilization"]
fn real_state_actions() {
    use augustus_eu4::assets::{
        dlc::{RulesPreset, assemble_rules},
        mods::ModCatalog,
    };
    let root = std::path::PathBuf::from(std::env::var_os("EU4_GAME_DIR").unwrap());
    let mut selection = RulesPreset::Base1375Free.selection();
    for dlc in [
        "dlc/dlc106_leviathan/dlc106.zip",
        "dlc/dlc077_cradle_of_civilization/dlc077.zip",
    ] {
        selection.dlcs.push(dlc.into());
    }
    let rules = assemble_rules(&root, &ModCatalog::default(), selection).unwrap();
    let (layer, _dir) = layer(
        "funds",
        &[(
            "decisions/site.txt",
            "country_decisions = { fund = { potential = { tag = FRA } effect = { add_adm_power = 200 change_government_reform_progress = 125 } ai_will_do = { factor = 0 } } }",
        )],
    );
    let stack = ContentStack::from_layers([rules.stack.layers(), &[layer]].concat());
    let g = opening(&stack).unwrap();
    let d = g.start_date();
    let mut w = g.into_world();
    let rules = w.economy_rules();
    let r = rules.centralization.as_ref().unwrap();
    assert_eq!(
        (r.adm, r.reform_milli, r.months, r.minimum_usage),
        (50, 50000, 60, Money::from(10))
    );
    assert_eq!(r.effects.len(), 3);
    assert_eq!(rules.pasha.len(), 5);
    eprintln!(
        "effects {:?} {:?} TUR {:?}",
        r.effects,
        rules.pasha,
        w.government_flag("TUR", "has_pashas")
    );
    let quote = |w: &World, tag: &str, action| {
        w.administration_assessment(tag)
            .unwrap()
            .areas
            .keys()
            .find_map(|area| w.quote_state_action(tag, area, action, d).ok())
    };
    act(&mut w, d, "fund");
    let central = quote(&w, "FRA", Centralize).unwrap();
    let area = central.area.clone();
    let base = w.administration_assessment("FRA").unwrap().areas[&area];
    let maintenance = bill(&w);
    w.execute(
        Command::StateAction {
            country: "FRA".into(),
            expected: central,
        },
        d,
    )
    .unwrap();
    let pasha = quote(&w, "TUR", AssignPasha).unwrap();
    let tur = pasha.area.clone();
    let province = pasha.provinces[0].0;
    let unrest = w.province_unrest(province, d).unwrap();
    let old = w.administration_assessment("TUR").unwrap().areas[&tur];
    let old_fee = w.monthly_state_maintenance("TUR").unwrap();
    w.execute(
        Command::StateAction {
            country: "TUR".into(),
            expected: pasha,
        },
        d,
    )
    .unwrap();
    let new = w.administration_assessment("TUR").unwrap().areas[&tur];
    assert!(new < old);
    let new_fee = w.monthly_state_maintenance("TUR").unwrap();
    assert!(new_fee < old_fee);
    eprintln!("TUR {tur} {old} -> {new}, maintenance {old_fee} -> {new_fee}");
    w.execute(
        Command::StateAction {
            country: "TUR".into(),
            expected: w.quote_state_action("TUR", &tur, RemovePasha, d).unwrap(),
        },
        d,
    )
    .unwrap();
    assert_eq!(w.administration_assessment("TUR").unwrap().areas[&tur], old);
    assert_eq!(
        w.script_catalog().pasha_removal,
        Some(("pasha_removed_modifier".into(), 3650))
    );
    let rows = &w.script_state().province_modifiers[&province];
    let row = rows
        .iter()
        .find(|m| m.id == "pasha_removed_modifier")
        .unwrap();
    assert_eq!(row.expires_on, d.checked_add_days(3650));
    assert_eq!(
        w.province_unrest(province, d).unwrap() - unrest,
        Money::from(5)
    );
    eprintln!(
        "TUR province {province}: unrest {unrest} -> {}, end {:?}",
        w.province_unrest(province, d).unwrap(),
        row.expires_on
    );
    assert_eq!(w.monthly_state_maintenance("TUR").unwrap(), old_fee);
    // Controlled clock jump exercises the actual completion day, not a five-year campaign.
    let end = d.checked_add_months(60).unwrap();
    let mut sim = Simulation::new(GameDate::new(end.year(), end.month(), end.day() - 1).unwrap());
    sim.advance_days(&mut w, 1, Some("FRA"));
    let current = w.administration_assessment("FRA").unwrap().areas[&area];
    eprintln!(
        "FRA {area} {base} -> {current}, maintenance {maintenance} -> {}",
        bill(&w)
    );
    assert!(current < base && bill(&w) < maintenance);
    let next = w.quote_state_action("FRA", &area, Centralize, end).unwrap();
    assert_eq!((next.adm_cost, next.reform_cost_milli), (50, 50000));
    let c = w.country("FRA").unwrap();
    let before = (c.monarch_power.adm, c.reform_progress_milli);
    w.execute(
        Command::StateAction {
            country: "FRA".into(),
            expected: next,
        },
        end,
    )
    .unwrap();
    let c = w.country("FRA").unwrap();
    assert_eq!(
        (
            before.0 - c.monarch_power.adm,
            before.1 - c.reform_progress_milli
        ),
        (50, 50000)
    );
    assert_eq!(
        w.administration_assessment("FRA").unwrap().areas[&area],
        current
    );
    let second = end.checked_add_months(60).unwrap();
    Simulation::new(GameDate::new(second.year(), second.month(), second.day() - 1).unwrap())
        .advance_days(&mut w, 1, Some("FRA"));
    let after = w.administration_assessment("FRA").unwrap().areas[&area];
    assert_eq!(base - current, current - after);
    eprintln!(
        "FRA second {area} {current} -> {after}, maintenance {}",
        bill(&w)
    );
}

#[test]
fn governing_threshold_and_stale_payment() {
    let g = &SCENARIO;
    let d = g.start_date();
    let mut w = g.state().clone();
    act(&mut w, d, "fund");
    let mut rules = w.economy_rules().clone();
    rules.centralization.as_mut().unwrap().minimum_usage = used(&w);
    w = w.with_economy_rules(rules);
    let mut old = w.quote_state_action("FRA", "delta", Centralize, d).unwrap();
    old.adm_cost = 0;
    let before = w.country("FRA").unwrap().clone();
    assert!(
        w.execute(
            Command::StateAction {
                country: "FRA".into(),
                expected: old
            },
            d
        )
        .is_err()
    );
    assert_eq!(
        before.monarch_power,
        w.country("FRA").unwrap().monarch_power
    );
    assert_eq!(
        before.reform_progress_milli,
        w.country("FRA").unwrap().reform_progress_milli
    );
    w.execute(order(&w, d, AssignPasha), d).unwrap();
    assert_eq!(
        w.quote_state_action("FRA", "delta", Centralize, d)
            .unwrap_err()
            .error_code(),
        "state.minimum_usage"
    );
    let expand = w.quote_infrastructure("FRA", 1, true).unwrap();
    w.execute(
        Command::ChangeInfrastructure {
            country: "FRA".into(),
            expected: expand,
        },
        d,
    )
    .unwrap();
    w.execute(order(&w, d, Centralize), d).unwrap();
    let mut saved =
        serde_json::to_value(SavedGame::capture(&w, &Simulation::new(d), "FRA")).unwrap();
    let state = &mut saved["land_conditions"]["states"]["FRA"]["delta"];
    state["unexpected"] = json!(true);
    assert!(serde_json::from_value::<SavedGame>(saved).is_err());
}

#[test]
fn repeated_centralization_preserves_completed_levels_and_charges_per_start() {
    let g = &SCENARIO;
    let mut w = g.state().clone();
    let mut sim = Simulation::new(g.start_date());
    let d = g.start_date();
    act(&mut w, d, "fund");
    let mut control = w.clone();
    let mut other = sim.clone();
    let mut day = d;
    for level in 0..2 {
        let prior = used(&w);
        let cmd = order(&w, day, Centralize);
        let c = w.country("FRA").unwrap();
        let paid = (c.monarch_power.adm, c.reform_progress_milli);
        w.execute(cmd.clone(), day).unwrap();
        assert!(w.execute(cmd, day).is_err());
        let c = w.country("FRA").unwrap();
        assert_eq!(
            (
                paid.0 - c.monarch_power.adm,
                paid.1 - c.reform_progress_milli
            ),
            (37, 12500)
        );
        w = load(g, &w, &sim);
        assert_eq!(
            w.state_actions("FRA", "delta").unwrap().0.completed(),
            level
        );
        assert_eq!(used(&w), prior);
        if level == 1 {
            let mut lost = w.clone();
            act(&mut lost, day, "cede");
            assert_eq!(
                load(g, &lost, &sim).state_actions("FRA", "delta"),
                Some((Centralization::None, false))
            );
            let mut demoted = w.clone();
            switch(&mut demoted, day, false);
            switch(&mut demoted, day, true);
            assert_eq!(
                load(g, &demoted, &sim).state_actions("FRA", "delta"),
                Some((Centralization::None, false))
            );
            let mut moved = w.clone();
            act(&mut moved, day, "move");
            assert_eq!(
                moved.state_actions("FRA", "delta").unwrap().0.completed(),
                1
            );
            let mut bad = serde_json::to_value(SavedGame::capture(&w, &sim, "FRA")).unwrap();
            bad["land_conditions"]["states"]["FRA"]["delta"]["centralization"]["Building"]["previous"] =
                json!(2);
            assert!(
                serde_json::from_value::<SavedGame>(bad)
                    .unwrap()
                    .restore(g.state())
                    .is_err()
            );
        }
        let next = day.checked_add_months(12).unwrap();
        sim.advance_days(&mut w, day.days_until(next) as u32, Some("FRA"));
        other.advance_days(&mut control, day.days_until(next) as u32, Some("FRA"));
        day = next;
        w = load(g, &w, &sim);
        assert_eq!(
            w.state_actions("FRA", "delta").unwrap().0.completed(),
            level + 1
        );
        assert_eq!(prior - used(&w), Money::new(117, 1));
        let raw = |w: &World| w.state_maintenance_breakdown("FRA").unwrap().monthly;
        assert_eq!(raw(&control) - raw(&w), Money::new(585, 3));
    }
    assert_eq!(
        w.quote_state_action("FRA", "delta", Centralize, day)
            .unwrap_err()
            .error_code(),
        "state.minimum_usage"
    );
    let growth = w.state_prosperity("FRA", "delta").unwrap();
    sim.advance_days(&mut w, 20, Some("FRA"));
    other.advance_days(&mut control, 20, Some("FRA"));
    let paid = |w: &World| {
        w.state_maintenance_breakdown("FRA")
            .unwrap()
            .last_payment
            .unwrap()
    };
    assert_eq!(paid(&control) - paid(&w), Money::new(585, 3));
    assert_eq!(
        w.state_prosperity("FRA", "delta").unwrap() - growth,
        Money::new(42, 2)
    );
    let day = sim.clock().date();
    act(&mut w, day, "move");
    assert_eq!(w.state_actions("FRA", "delta").unwrap().0.completed(), 2);
    assert_eq!(
        w.quote_state_action("FRA", "delta", Centralize, day)
            .unwrap_err()
            .error_code(),
        "state.capital"
    );
}

#[test]
fn centralization_floor_keeps_expansion_flat_charge() {
    let g = &SCENARIO;
    let mut rules = g.state().economy_rules().clone();
    let r = rules.centralization.as_mut().unwrap();
    r.minimum_usage = Money::ONE;
    r.effects.insert(
        ModifierKey::StateGoverningCost,
        ModifierValue::Permille(-200),
    );
    let mut w = g.state().clone().with_economy_rules(rules);
    let mut sim = Simulation::new(g.start_date());
    act(&mut w, g.start_date(), "fund");
    w.execute(
        Command::ChangeInfrastructure {
            country: "FRA".into(),
            expected: w.quote_infrastructure("FRA", 1, true).unwrap(),
        },
        g.start_date(),
    )
    .unwrap();
    for level in 1..=6 {
        let d = sim.clock().date();
        if level == 4 {
            act(&mut w, d, "fund");
        }
        w.execute(order(&w, d, Centralize), d).unwrap();
        sim.advance_days(
            &mut w,
            d.days_until(d.checked_add_months(12).unwrap()) as u32,
            Some("FRA"),
        );
        assert_eq!(
            w.state_actions("FRA", "delta").unwrap().0.completed(),
            level
        );
    }
    let full = bill(&w);
    let usage = used(&w);
    let today = sim.clock().date();
    linked_policy::set(&mut w, today, "budget", true);
    assert!(bill(&w) < full);
    assert_eq!(used(&w), usage);
    linked_policy::set(&mut w, today, "budget", false);
    assert_eq!(bill(&w), full);
    let a = w.administration_assessment("FRA").unwrap();
    assert_eq!(a.provinces[&1].used, Money::from(6));
    assert_eq!(a.provinces[&3].used, Money::new(2, 1));
    assert!(
        w.ai_centralize_state("FRA", sim.clock().date(), &[])
            .is_none()
    );
}

fn transition(w: &World, id: u32) -> Option<GameDate> {
    let rows = w.script_state().province_modifiers.get(&id)?;
    let mut matching = rows.iter().filter(|m| m.id == "transition");
    let row = matching.next()?;
    assert!(matching.next().is_none());
    row.expires_on
}

#[test]
fn pasha_removal_extends_owner_provinces_and_expires_after_cession() {
    let g = &SCENARIO;
    let mut w = g.state().clone();
    let d = g.start_date();
    let mut sim = Simulation::new(d);
    let plain = w.clone();
    assert_eq!(
        w.script_catalog().pasha_removal,
        Some(("transition".into(), 24))
    );
    w.execute(order(&w, d, AssignPasha), d).unwrap();
    let mut divided = w.clone();
    act(&mut divided, d, "cede");
    divided.execute(order(&divided, d, RemovePasha), d).unwrap();
    assert_eq!(transition(&divided, 1), None);
    assert_eq!(transition(&divided, 3), d.checked_add_days(24));
    let cmd = order(&w, d, RemovePasha);
    w.execute(cmd.clone(), d).unwrap();
    assert!(w.execute(cmd, d).is_err());
    w = load(g, &w, &sim);
    for id in [1, 3] {
        assert_eq!(transition(&w, id), d.checked_add_days(24));
        assert_eq!(
            w.province_unrest(id, d).unwrap() - plain.province_unrest(id, d).unwrap(),
            Money::new(275, 2)
        );
    }
    assert!(w.province_annual_tax(3) < plain.province_annual_tax(3));
    let days = |state: &World| {
        state
            .recruitment_terms(3, augustus_core::UnitKind::Infantry)
            .1
    };
    assert!(days(&w) > days(&plain));
    assert_eq!(transition(&w, 2), None);
    sim.advance_days(&mut w, 5, Some("FRA"));
    let day = sim.clock().date();
    w.execute(order(&w, day, AssignPasha), day).unwrap();
    w.execute(order(&w, day, RemovePasha), day).unwrap();
    assert_eq!(
        w.province_unrest(1, day).unwrap() - plain.province_unrest(1, day).unwrap(),
        Money::new(275, 2)
    );
    act(&mut w, day, "cede");
    w = load(g, &w, &sim);
    assert_eq!(transition(&w, 1), None);
    assert_eq!(transition(&w, 3), d.checked_add_days(48));
    sim.advance_days(&mut w, 42, Some("FRA"));
    assert_eq!(transition(&w, 3), d.checked_add_days(48));
    let before = w.province_unrest(3, sim.clock().date()).unwrap();
    sim.advance_days(&mut w, 1, Some("FRA"));
    assert_eq!(transition(&w, 1), None);
    assert_eq!(transition(&w, 3), None);
    assert_eq!(
        before - w.province_unrest(3, sim.clock().date()).unwrap(),
        Money::new(275, 2)
    );
}

#[test]
fn loss_of_government_ability_clears_assignments_without_manual_removal() {
    let g = &SCENARIO;
    let mut w = g.state().clone();
    let d = g.start_date();
    let sim = Simulation::new(d);
    w.execute(order(&w, d, AssignPasha), d).unwrap();
    let stale = order(&w, d, RemovePasha);
    let assigned = serde_json::to_value(SavedGame::capture(&w, &sim, "FRA")).unwrap();
    let mut replay = load(g, &w, &sim);
    for candidate in [&mut w, &mut replay] {
        act(candidate, d, "elect");
        assert_eq!(candidate.government_flag("FRA", "has_pashas"), Some(false));
        assert_eq!(
            candidate.state_actions("FRA", "delta"),
            Some((Centralization::None, false))
        );
        assert_eq!(transition(candidate, 1), None);
        let mut bad = serde_json::to_value(SavedGame::capture(candidate, &sim, "FRA")).unwrap();
        bad["land_conditions"]["states"]["FRA"]["delta"] =
            assigned["land_conditions"]["states"]["FRA"]["delta"].clone();
        assert!(
            serde_json::from_value::<SavedGame>(bad)
                .unwrap()
                .restore(g.state())
                .is_err()
        );
        assert!(candidate.execute(stale.clone(), d).is_err());
        assert!(
            candidate
                .quote_state_action("FRA", "delta", AssignPasha, d)
                .is_err()
        );
        assert_eq!(used(candidate), used(g.state()));
        assert_eq!(candidate.province_effective_autonomy_milli(3), Some(0));
        *candidate = load(g, candidate, &sim);
        act(candidate, d, "crown");
        assert_eq!(
            candidate.state_actions("FRA", "delta"),
            Some((Centralization::None, false))
        );
        candidate
            .execute(order(candidate, d, AssignPasha), d)
            .unwrap();
    }
}

#[test]
fn isolationism_promote_and_state_growth() {
    let g = &SCENARIO;
    let d = g.start_date();
    let mut w = g
        .state()
        .clone()
        .with_culture_rules(augustus_core::CultureRules {
            promote_cost_dip: 100,
            demote_cost_dip: 50,
            base_max_accepted_cultures: 2,
            ..Default::default()
        });
    act(&mut w, d, "temple_start");
    for cost in [80, 100] {
        let mut trial = w.clone();
        assert_eq!(trial.culture_rank_cost_dip("FRA", true), Some(cost));
        assert_eq!(trial.culture_rank_cost_dip("FRA", false), Some(50));
        let dip = |w: &World| w.country("FRA").unwrap().monarch_power.dip;
        let before = dip(&trial);
        trial
            .execute(
                Command::PromoteCulture {
                    country: "FRA".into(),
                    culture: "creek".into(),
                },
                d,
            )
            .unwrap();
        assert_eq!(before - dip(&trial), cost);
        if cost == 80 {
            act(&mut w, d, "temple_next");
        }
    }
    act(&mut w, d, "fund");
    w.execute(order(&w, d, Centralize), d).unwrap();
    let finish = d.checked_add_months(12).unwrap();
    Simulation::new(d).advance_days(&mut w, d.days_until(finish) as u32, Some("FRA"));
    let mut control = w.clone();
    act(&mut w, finish, "temple_next");
    for world in [&mut w, &mut control] {
        Simulation::new(finish).advance_days(world, 20, Some("FRA"));
    }
    assert_eq!(
        w.state_prosperity("FRA", "delta").unwrap()
            - control.state_prosperity("FRA", "delta").unwrap(),
        Money::new(5, 1)
    );
}
