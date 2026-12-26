// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::script::{
    Evaluator, ProvinceGeography, ScopeContext, ScopeRef, ScopeTarget, ScriptCatalog, TriBool,
    TriggerExpr as T,
};
use crate::world::trade::test_fixtures::military_rules;
use crate::{
    Command, Country, Development, EventKind, EventSink, PoliticsRules, Province, SavedGame,
    Simulation,
};
use CoreGrade::*;

fn day(month: u8) -> GameDate {
    GameDate::new(1500, month, 1).unwrap()
}

fn map(enabled: bool, adm: u32) -> World {
    let mut a = Country::new("AAA");
    a.capital = Some(1);
    a.monarch_power.adm = adm;
    let mut b = Country::new("BBB");
    b.capital = Some(5);
    let mut catalog = ScriptCatalog::default();
    catalog.celestial_rules.enabled = enabled;
    let mut provinces = std::collections::BTreeMap::new();
    let mut geo = std::collections::BTreeMap::new();
    for (id, area) in [
        (1, "home"),
        (2, "home"),
        (3, "bay"),
        (4, "bay"),
        (5, "bay"),
        (6, ""),
        (7, "bay"),
        (8, ""),
        (9, "cape"),
        (10, "cape"),
    ] {
        let mut p = Province::new(if id == 8 {
            ProvinceKind::Sea
        } else {
            ProvinceKind::Land
        });
        if !matches!(id, 7 | 8) {
            p.owner = Some(if id == 5 { "BBB" } else { "AAA" }.into());
            p.controller = p.owner.clone();
            p.development = Development {
                tax: Some(5),
                production: Some(3),
                manpower: Some(2),
            };
            if !matches!(id, 2 | 4 | 10) {
                p.cores.insert(p.owner.clone().unwrap());
            }
        }
        if matches!(id, 1 | 3) {
            p.cores.insert("BBB".into());
        }
        if id == 3 {
            p.local_autonomy_milli = 12_000;
        }
        if id == 9 {
            p.local_autonomy_milli = 95_000;
        }
        provinces.insert(id, p);
        if !area.is_empty() {
            geo.insert(
                id,
                ProvinceGeography {
                    area: Some(area.into()),
                    ..Default::default()
                },
            );
        }
    }
    World::new([a, b], provinces, 1..=10, [], military_rules(), [])
        .unwrap()
        .with_script_geography(geo)
        .with_script_catalog(catalog)
        .with_politics_rules(PoliticsRules {
            core_months: 1,
            autonomy_peace_decay_milli: 0,
            ..Default::default()
        })
        .with_opening_states()
}

fn change(w: &mut World, area: &str, state: bool, date: GameDate) {
    let expected = w.quote_area_status("AAA", area, state, date).unwrap();
    w.execute(
        Command::SetAreaStatus {
            country: "AAA".into(),
            expected,
        },
        date,
    )
    .unwrap();
}

#[test]
fn state_scripts_distinguish_uncored_state_land_from_territorial_and_foreign_cores() {
    for enabled in [false, true] {
        let mut w = map(enabled, 500);
        change(&mut w, "bay", false, day(1));
        assert!(w.is_state("BBB", "bay"));
        assert_eq!(
            w.state_prosperity("BBB", "bay"),
            enabled.then_some(Money::ZERO)
        );
        assert_eq!(
            w.owned_state_provinces("AAA").collect::<Vec<_>>(),
            [1, 2, 9, 10]
        );
        assert_eq!(w.land_status("AAA", 5), LandStatus::Foreign);
        assert_eq!(w.land_status("AAA", 6), LandStatus::UnknownGeography);
        assert_eq!(w.land_status("AAA", 7), LandStatus::Unowned);
        assert_eq!(w.land_status("AAA", 8), LandStatus::NonLand);
        let e = Evaluator::new(&w, day(1), None);
        let eval = |id, t| e.eval_tri(&ScopeContext::new(ScopeTarget::Province(id)), &t);
        assert_eq!(eval(2, T::IsState), TriBool::True);
        assert_eq!(eval(3, T::IsState), TriBool::False);
        assert_eq!(eval(6, T::IsState), TriBool::Unknown);
        for (id, full, half, any) in [
            (1, true, false, true),
            (2, false, false, false),
            (3, false, true, true),
            (6, false, false, true),
        ] {
            assert_eq!(eval(id, T::IsStateCore(ScopeRef::Owner)), full.into());
            assert_eq!(eval(id, T::IsTerritorialCore(ScopeRef::Owner)), half.into());
            assert_eq!(eval(id, T::IsCore(ScopeRef::Owner)), any.into());
        }
        let foreign = ScopeRef::CountryTag("BBB".into());
        assert_eq!(eval(1, T::IsCore(foreign.clone())), TriBool::True);
        assert_eq!(eval(1, T::IsStateCore(foreign)), TriBool::False);
        let all_except = |id| {
            e.eval_bool(
                &ScopeContext::country("AAA"),
                &T::AllStateProvince(Box::new(T::Not(Box::new(T::ProvinceId(id))))),
            )
        };
        assert!(!all_except(2));
        assert!(all_except(3));
    }
}

#[test]
fn core_all_and_upgrade_charge_once_and_preserve_overextension_and_stored_autonomy() {
    let mut w = map(false, 500);
    let mut sim = Simulation::new(day(1));
    assert_eq!(
        w.quote_area_status("AAA", "home", false, day(1)),
        Err(PoliticsError::CapitalState)
    );
    change(&mut w, "bay", false, day(1));
    assert_eq!(w.province_effective_autonomy_milli(3), Some(90_000));
    assert_eq!(w.province_effective_autonomy_milli(4), Some(90_000));
    assert_eq!(w.province_effective_autonomy_milli(2), Some(75_000));
    assert_eq!(w.province_effective_autonomy_milli(1), Some(0));
    let expected = w.quote_core_all("AAA", &[4, 2], day(1)).unwrap();
    assert_eq!(expected.total_adm, 150);
    assert_eq!(expected.targets[0].province, 2);
    let cmd = Command::CoreAll {
        country: "AAA".into(),
        expected,
    };
    let mut poor = map(false, 149);
    change(&mut poor, "bay", false, day(1));
    assert!(matches!(
        poor.execute(cmd.clone(), day(1)),
        Err(crate::CommandError::Politics(
            PoliticsError::InsufficientMonarchPower { .. }
        ))
    ));
    assert_eq!(poor.country("AAA").unwrap().monarch_power.adm, 149);
    assert!(
        [2, 4]
            .iter()
            .all(|&id| poor.province(id).unwrap().coring.is_none())
    );
    w.execute(cmd.clone(), day(1)).unwrap();
    assert!(w.execute(cmd, day(1)).is_err());
    assert_eq!(w.country("AAA").unwrap().monarch_power.adm, 350);
    let mut sink = EventSink::new(128);
    sim.advance_days_with_events(&mut w, 31, None, Some(&mut sink));
    assert_eq!(
        sink.drain()
            .filter(|e| matches!(e.kind, EventKind::CoreCompleted { .. }))
            .count(),
        2
    );
    assert_eq!(w.core_grade("AAA", 2), Some(Full));
    assert_eq!(w.core_grade("AAA", 4), Some(Territorial));
    assert_eq!(w.country_overextension_permille("AAA"), Some(400));
    change(&mut w, "bay", true, day(2));
    assert_eq!(w.core_grade("AAA", 3), Some(Territorial));
    assert_eq!(w.province_effective_autonomy_milli(3), Some(50_000));
    let expected = w.quote_upgrade_core("AAA", 3, day(2)).unwrap();
    assert_eq!(expected.total_adm, 50);
    let cmd = Command::UpgradeCore {
        country: "AAA".into(),
        expected,
    };
    let before = w.country("AAA").unwrap().monarch_power.adm;
    w.execute(cmd.clone(), day(2)).unwrap();
    assert_eq!(
        w.quote_area_status("AAA", "bay", false, day(2)),
        Err(PoliticsError::PendingCore)
    );
    assert_eq!(w.cancel_coring("AAA", 3, day(2)), Ok(50));
    assert!(w.execute(cmd, day(2)).is_err());
    let expected = w.quote_upgrade_core("AAA", 3, day(2)).unwrap();
    w.execute(
        Command::UpgradeCore {
            country: "AAA".into(),
            expected,
        },
        day(2),
    )
    .unwrap();
    assert_eq!(w.country("AAA").unwrap().monarch_power.adm, before - 50);
    sim.advance_days_with_events(&mut w, 28, None, Some(&mut sink));
    assert!(
        !sink
            .drain()
            .any(|e| matches!(e.kind, EventKind::CoreCompleted { .. }))
    );
    assert_eq!(w.country_overextension_permille("AAA"), Some(400));
    assert_eq!(w.core_grade("AAA", 3), Some(Full));
    assert_eq!(w.province_effective_autonomy_milli(3), Some(12_000));
    change(&mut w, "bay", false, day(3));
    change(&mut w, "cape", false, day(3));
    assert_eq!(w.core_grade("AAA", 3), Some(Territorial));
    assert_eq!(w.core_grade("BBB", 3), Some(LegacyUnclassified));
    assert_eq!(w.province_effective_autonomy_milli(9), Some(95_000));
}

#[test]
fn v18_restore_uses_saved_states_and_keeps_paid_orders_and_foreign_cores() {
    let opening = map(false, 500);
    let mut w = opening.clone().with_politics_rules(PoliticsRules {
        core_months: 2,
        core_adm_per_dev: 8,
        ..Default::default()
    });
    change(&mut w, "bay", false, day(1));
    w.start_coring("AAA", 4, day(1)).unwrap();
    let sim = Simulation::new(day(1));
    let bytes = serde_json::to_vec(&SavedGame::capture(&w, &sim, "AAA")).unwrap();
    let saved: SavedGame = serde_json::from_slice(&bytes).unwrap();
    let mut restored = saved.restore(&opening).unwrap();
    let world = &mut restored.world;
    assert_eq!(world.core_grade("AAA", 1), Some(Full));
    assert_eq!(world.core_grade("BBB", 1), Some(LegacyUnclassified));
    assert_eq!(world.core_grade("AAA", 6), Some(LegacyUnclassified));
    assert_eq!(world.core_grade("AAA", 3), Some(Territorial));
    assert_eq!(world.core_grade("AAA", 4), None);
    assert_eq!(world.province(3).unwrap().local_autonomy_milli, 12_000);
    assert_eq!(world.country("AAA").unwrap().monarch_power.adm, 460);
    let order = world.province(4).unwrap().coring.as_ref().unwrap();
    assert_eq!(order.paid_adm, 40);
    assert_eq!(order.task.started_on, day(1));
    assert_eq!(order.task.completes_on, day(3));
    assert_eq!(
        order.transition,
        Some(CoreTransition {
            order: CoreOrder::LegacyPaid,
            to: Territorial
        })
    );
    assert_eq!(
        world.quote_area_status("AAA", "bay", true, day(1)),
        Err(PoliticsError::PendingCore)
    );
    restored.simulation.advance_days(world, 59, None);
    assert_eq!(world.core_grade("AAA", 4), Some(Territorial));
}

#[test]
fn cession_and_colonial_takeover_reconcile_both_owners_and_new_capitals() {
    use crate::debug::{DebugCommand, DebugContext, execute_debug};
    use crate::{ColonialRegionDef, ColonyRules};
    let mut w = map(false, 500);
    let mut sim = Simulation::new(day(1));
    let mut player = None;
    let mut tainted = false;
    let mut context =
        DebugContext::when_enabled(true, &mut w, &mut sim, &mut player, &mut tainted).unwrap();
    execute_debug(
        &mut context,
        DebugCommand::OwnProvince {
            province: 1,
            country: Some("BBB".into()),
            with_core: false,
        },
    )
    .unwrap();
    assert_eq!(w.country("AAA").unwrap().capital, Some(2));
    assert!(w.is_state("AAA", "home"));
    assert_eq!(w.core_grade("BBB", 1), Some(Territorial));
    assert_eq!(w.core_grade("AAA", 1), Some(Full));
    assert_eq!(w.land_status("BBB", 1), LandStatus::Territory);
    let region = ColonialRegionDef {
        id: "isles".into(),
        color_rgb: [1, 20, 19],
        provinces: vec![10, 9],
        names: vec![],
        tax_income: None,
        native_size: None,
        native_ferocity: None,
        native_hostileness: None,
        trade_goods: vec![],
        cultures: vec![],
        religions: vec![],
    };
    w = w.with_colony_rules(ColonyRules {
        region_defs: [(region.id.clone(), region)].into(),
        max_crown_colonies: 1,
        ..Default::default()
    });
    w.start_coring("AAA", 10, day(1)).unwrap();
    sim.advance_days(&mut w, 31, None);
    assert_eq!(w.country("C00").unwrap().capital, Some(9));
    assert!(!w.is_state("AAA", "cape"));
    assert!(w.is_state("C00", "cape"));
    assert_eq!(w.province(9).unwrap().local_autonomy_milli, 0);
    for id in [9, 10] {
        assert_eq!(w.land_status("C00", id), LandStatus::State);
        assert_eq!(w.core_grade("C00", id), Some(Full));
        assert_eq!(w.core_grade("AAA", id), Some(Full));
    }
}
