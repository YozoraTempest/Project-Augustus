// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::politics::CoreOrder;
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
        for predicate in [T::IsStateCore, T::IsTerritorialCore] {
            let check = predicate(ScopeRef::CountryTag("AAA".into()));
            assert_eq!(eval(2, check.clone()), TriBool::False);
            assert_eq!(eval(999, check.clone()), TriBool::Unknown);
            assert_eq!(eval(999, T::Not(Box::new(check))), TriBool::Unknown);
        }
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
fn maps_without_areas_keep_full_price_and_core_membership_without_creating_states() {
    let mut country = Country::new("AAA");
    country.monarch_power.adm = 100;
    let mut land = map(false, 100).province(2).unwrap().clone();
    land.set_core_grade("BBB", Some(Full));
    land.cores.clear();
    land.set_core_grade("BBB", Some(Territorial));
    let mut w = World::new([country], [(2, land)].into(), [2], [], military_rules(), [])
        .unwrap()
        .with_script_geography(
            [(
                2,
                ProvinceGeography {
                    terrain: Some("grass".into()),
                    ..Default::default()
                },
            )]
            .into(),
        )
        .with_politics_rules(PoliticsRules {
            core_months: 1,
            ..Default::default()
        })
        .with_opening_states();
    assert_eq!(w.core_grade("BBB", 2), Some(Territorial));
    assert!(w.province(2).unwrap().cores.contains("BBB"));
    assert_eq!(w.quote_coring("AAA", 2, day(1)).unwrap().paid_adm, 100);
    w.execute(
        Command::StartCoring {
            country: "AAA".into(),
            province: 2,
        },
        day(1),
    )
    .unwrap();
    assert_eq!(w.country("AAA").unwrap().monarch_power.adm, 0);
    Simulation::new(day(1)).advance_days(&mut w, 31, None);
    assert_eq!(w.core_grade("AAA", 2), Some(LegacyUnclassified));
    assert_eq!(w.land_status("AAA", 2), LandStatus::UnknownGeography);
    assert!(w.owned_state_provinces("AAA").next().is_none());
    let partial = map(false, 500).with_script_geography(
        [(
            1,
            ProvinceGeography {
                area: Some("home".into()),
                ..Default::default()
            },
        )]
        .into(),
    );
    assert_eq!(
        partial.quote_coring("AAA", 4, day(1)),
        Err(PoliticsError::UnknownArea)
    );
}

#[test]
fn synced_coring_completes_with_or_without_an_ownership_reindex() {
    use crate::sync::{AuthoritativeDelta, SeatFrame, SeatSyncTarget};
    let opening = map(false, 500);
    let mut w = opening.clone();
    change(&mut w, "bay", false, day(1));
    let frame = || SeatFrame {
        date: day(1),
        humans: &["AAA"],
        events: &[],
    };
    let (_, mut cursor) =
        w.extract_seat_baseline(SeatSyncTarget::Country("AAA".into()), &[2; 11], frame());
    let mut source = w.clone();
    source.take_change_log();
    source
        .execute(
            Command::StartCoring {
                country: "AAA".into(),
                province: 4,
            },
            day(1),
        )
        .unwrap();
    let patch = source.extract_seat_delta(&mut cursor, frame(), source.change_log(), None);
    let mut patch: AuthoritativeDelta =
        serde_json::from_slice(&serde_json::to_vec(&patch).unwrap()).unwrap();
    for reindex in [false, true] {
        let mut receiver = w.clone();
        if reindex {
            patch.provinces.get_mut(&4).unwrap().development =
                Some(source.province(4).unwrap().development);
        }
        receiver
            .apply_authoritative_patch(&opening, &patch)
            .unwrap();
        if reindex {
            assert_eq!(
                receiver
                    .province(4)
                    .unwrap()
                    .coring
                    .as_ref()
                    .unwrap()
                    .transition,
                Some(CoreTransition {
                    order: CoreOrder::LegacyPaid,
                    to: Territorial
                })
            );
        }
        Simulation::new(day(1)).advance_days(&mut receiver, 31, None);
        assert_eq!(receiver.core_grade("AAA", 4), Some(Territorial));
        assert_eq!(receiver.country_overextension_permille("AAA"), Some(800));
    }
}

#[test]
fn missionary_prepayment_tracks_effective_autonomy_across_area_changes() {
    use crate::{Faith, ReligionRules};
    let opening = map(false, 500);
    let mut a = opening.country("AAA").unwrap().clone();
    a.religion = Some("sun".into());
    a.finances.refund(Money::from(500));
    let mut bay = opening.province(3).unwrap().clone();
    bay.religion = Some("moon".into());
    let mut w = World::new(
        [a],
        [(1, opening.province(1).unwrap().clone()), (3, bay)].into(),
        [1, 3],
        [],
        military_rules(),
        [],
    )
    .unwrap()
    .with_script_geography(
        [(1, "home"), (3, "bay")]
            .map(|(id, area)| {
                (
                    id,
                    ProvinceGeography {
                        area: Some(area.into()),
                        ..Default::default()
                    },
                )
            })
            .into(),
    )
    .with_opening_states()
    .with_religion_rules(ReligionRules {
        base_strength_permille: 30_000,
        faiths: [
            ("sun".into(), Faith::default()),
            ("moon".into(), Faith::default()),
        ]
        .into(),
        ..Default::default()
    });
    let cost = |w: &World| w.quote_conversion("AAA", 3, day(1)).unwrap().paid;
    let full = cost(&w);
    change(&mut w, "bay", false, day(1));
    let territory = cost(&w);
    change(&mut w, "bay", true, day(1));
    assert!(full < cost(&w) && cost(&w) < territory);
    assert_eq!(w.province(3).unwrap().local_autonomy_milli, 12_000);
}

#[test]
fn unification_grants_a_core_and_invalidates_script_conditions() {
    use crate::{DiplomacyState, HreReformDef, HreRules, HreState, SubjectKind};
    let opening = map(false, 500);
    let countries = ["AAA", "BBB"].map(|tag| opening.country(tag).unwrap().clone());
    let land = [1, 5].map(|id| {
        let mut p = opening.province(id).unwrap().clone();
        p.hre = true;
        (id, p)
    });
    let mut ties = DiplomacyState::default();
    ties.add_subject("AAA", "BBB", SubjectKind::Vassal);
    let mut w = World::new(countries, land.into(), [1, 5], [], military_rules(), [])
        .unwrap()
        .with_diplomacy(ties)
        .with_hre(
            HreRules {
                reform_cost_milli: 50_000,
                reform_ia_acceptance: 1,
                nodlc_reforms: vec![HreReformDef {
                    id: "union".into(),
                    unifies_empire: true,
                    ..Default::default()
                }],
                ..Default::default()
            },
            HreState {
                emperor: Some("AAA".into()),
                authority_milli: 100_000,
                ..Default::default()
            },
        );
    w.take_change_log();
    assert_eq!(w.core_grade("AAA", 5), None);
    w.execute(
        Command::EnactImperialReform {
            country: "AAA".into(),
            reform_id: "union".into(),
        },
        day(1),
    )
    .unwrap();
    assert!(w.province(5).unwrap().cores.contains("AAA"));
    assert!(w.change_log().domains.contains(D::SCRIPT));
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
fn restore_uses_saved_states_and_keeps_paid_orders_and_foreign_cores() {
    let opening = map(false, 500);
    let mut w = opening.clone().with_politics_rules(PoliticsRules {
        core_months: 2,
        core_adm_per_dev: 8,
        ..Default::default()
    });
    change(&mut w, "bay", false, day(1));
    w.start_coring("AAA", 4, day(1)).unwrap();
    let sim = Simulation::new(day(1));
    let current = serde_json::json!(crate::SaveEnvelope {
        schema_version: crate::SAVE_SCHEMA_VERSION,
        rules_selection: Default::default(),
        module_id: "eu4".into(),
        content_root: "mini".into(),
        opening_date: day(1),
        debug_tainted: false,
        game: SavedGame::capture(&w, &sim, "AAA")
    });
    let saved = crate::SaveCodec::decode_json(&serde_json::to_vec(&current).unwrap())
        .unwrap()
        .game;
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
            order: CoreOrder::First,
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

#[test]
fn release_restores_partial_core_paid_upgrade_expansions_and_both_traditions() {
    use crate::{
        SAVE_SCHEMA_VERSION, SaveCodec, SaveEnvelope,
        tradition::{Branch, TraditionSource},
    };
    let opening = map(false, 500);
    let mut w = opening.clone();
    change(&mut w, "bay", false, day(1));
    change(&mut w, "bay", true, day(1));
    let expected = w.quote_upgrade_core("AAA", 3, day(1)).unwrap();
    w.execute(
        Command::UpgradeCore {
            country: "AAA".into(),
            expected,
        },
        day(1),
    )
    .unwrap();
    w.restore_administration_expansions([("AAA".into(), 2)].into())
        .unwrap();
    for (branch, amount) in [(Branch::Army, 1_123_457), (Branch::Navy, 3_456_789)] {
        assert_eq!(
            w.change_tradition("AAA", branch, amount, TraditionSource::Script, day(1)),
            Some(amount)
        );
    }
    let sim = Simulation::new(day(1));
    let save = SaveEnvelope {
        schema_version: SAVE_SCHEMA_VERSION,
        rules_selection: Default::default(),
        module_id: "eu4".into(),
        content_root: "mini".into(),
        opening_date: day(1),
        debug_tainted: false,
        game: SavedGame::capture(&w, &sim, "AAA"),
    };
    let bytes = SaveCodec::encode_json(&save).unwrap();
    let mut restored = SaveCodec::decode_current_json(&bytes)
        .unwrap()
        .game
        .restore(&opening)
        .unwrap();
    assert_eq!(
        w.capture_administration_expansions(),
        restored.world.capture_administration_expansions()
    );
    assert_eq!(w.capture_traditions(), restored.world.capture_traditions());
    assert_eq!(restored.world.province(3), w.province(3));
    assert_eq!(restored.world.core_grade("AAA", 3), Some(Territorial));
    assert_eq!(restored.world.cancel_coring("AAA", 3, day(1)), Ok(50));
    assert!(restored.world.cancel_coring("AAA", 3, day(1)).is_err());
    let mut broken: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    broken["game"]["administration"]["projects"]["3"]["order"] = "first".into();
    assert!(
        SaveCodec::decode_current_json(&serde_json::to_vec(&broken).unwrap())
            .unwrap()
            .game
            .restore(&opening)
            .is_err()
    );
}

#[test]
fn exhaustion_requotes_core_all_but_keeps_paid_dates_and_refunds() {
    use crate::{EconomyRules, ModifierKey::*, ModifierValue};
    let opening = map(false, 500)
        .with_politics_rules(PoliticsRules {
            core_months_minimum: 6,
            core_months_maximum: 240,
            ..Default::default()
        })
        .with_economy_rules(EconomyRules {
            war_exhaustion_permille: [(CoreCreationCost, 30)].into(),
            base_modifiers: [
                (AllPowerCost, ModifierValue::Permille(-100)),
                (AdministrativeEfficiency, ModifierValue::Permille(100)),
            ]
            .into(),
            ..Default::default()
        });
    let mut w = opening.clone();
    change(&mut w, "bay", false, day(1));
    let quote = |w: &World| w.quote_core_all("AAA", &[2, 4], day(1)).unwrap();
    let old = quote(&w);
    assert_eq!(old.total_adm, 81 + 41);
    assert_eq!(
        old.targets[0].completes_on,
        day(1).checked_add_months(36).unwrap()
    );
    w.country_mut("AAA").unwrap().war_exhaustion_milli = 5000;
    let confirm = |expected| Command::CoreAll {
        country: "AAA".into(),
        expected,
    };
    assert!(matches!(
        w.execute(confirm(old), day(1)),
        Err(crate::CommandError::Politics(
            PoliticsError::StaleAdministrationQuote
        ))
    ));
    assert_eq!(w.country("AAA").unwrap().monarch_power.adm, 500);
    let fresh = quote(&w);
    assert_eq!(fresh.total_adm, 94 + 47);
    let end = day(1).checked_add_months(41).unwrap();
    assert!(fresh.targets.iter().all(|t| t.completes_on == end));
    w.execute(confirm(fresh), day(1)).unwrap();
    assert_eq!(w.country("AAA").unwrap().monarch_power.adm, 359);
    w.country_mut("AAA").unwrap().war_exhaustion_milli = 0;
    assert_eq!(w.cancel_coring("AAA", 4, day(1)).unwrap(), 47);
    assert_eq!(w.quote_coring("AAA", 4, day(1)).unwrap().paid_adm, 41);
    let mut resumed = SavedGame::capture(&w, &Simulation::new(day(1)), "AAA")
        .restore(&opening)
        .unwrap()
        .world;
    for w in [&mut w, &mut resumed] {
        let before = day(1).checked_add_months(40).unwrap();
        w.complete_corings(before, None);
        let paid = w.province(2).unwrap().coring.as_ref().unwrap();
        assert_eq!(paid.paid_adm, 94);
        assert_eq!(
            paid.task.progress(before).remaining_days,
            before.days_until(end) as u32
        );
        w.complete_corings(end, None);
        assert_eq!(w.core_grade("AAA", 2), Some(Full));
    }
}

#[test]
fn removing_pasha_reprices_only_the_owners_provinces_in_the_same_area() {
    use crate::{EconomyRules, LocalYieldSource, ModifierKey::MinLocalAutonomy, ModifierValue};
    for declared in [false, true] {
        let mut rules = EconomyRules::default();
        rules
            .pasha
            .insert(MinLocalAutonomy, ModifierValue::Flat(Money::from(30)));
        if declared {
            rules
                .local_yields
                .entry(LocalYieldSource::FullCore)
                .or_default()
                .insert(MinLocalAutonomy, ModifierValue::Flat(Money::ZERO));
        }
        let mut w = map(false, 500).with_economy_rules(rules);
        w.land_conditions
            .states
            .get_mut("AAA")
            .unwrap()
            .get_mut("bay")
            .unwrap()
            .pasha = true;
        let check = |w: &World, floor| {
            assert_eq!(
                w.province_trade_power(3).unwrap().effective_autonomy_milli,
                floor
            );
            assert_eq!(w.province_effective_autonomy_milli(3), Some(floor));
            assert_eq!(
                w.province_modifier_breakdown(5, MinLocalAutonomy)
                    .unwrap()
                    .flat_total,
                Money::ZERO
            );
        };
        check(&w, 30_000);
        let expected = w
            .quote_state_action("AAA", "bay", actions::StateAction::RemovePasha, day(1))
            .unwrap();
        w.execute(
            Command::StateAction {
                country: "AAA".into(),
                expected,
            },
            day(1),
        )
        .unwrap();
        check(&w, 12_000);
    }
}

#[test]
fn autonomy_distinguishes_zero_from_missing_floor_across_same_day_area_changes() {
    use crate::{
        EconomyRules, LocalYieldSource::TerritoryCore, ModifierKey::MinLocalAutonomy, ModifierValue,
    };
    for (declared, expected) in [(false, 90_000), (true, 12_000)] {
        let mut rules = EconomyRules::default();
        let row = rules.local_yields.entry(TerritoryCore).or_default();
        if declared {
            row.insert(MinLocalAutonomy, ModifierValue::Flat(Money::ZERO));
        }
        let mut w = map(false, 500).with_economy_rules(rules);
        let check = |w: &World, value| {
            assert_eq!(w.province_effective_autonomy_milli(3), Some(value));
            let power = w.province_trade_power(3).unwrap();
            assert_eq!(power.stored_autonomy_milli, 12_000);
            assert_eq!(power.effective_autonomy_milli, value);
        };
        check(&w, 12_000);
        change(&mut w, "bay", false, day(1));
        check(&w, expected);
        change(&mut w, "bay", true, day(1));
        check(&w, 50_000);
    }
}

#[test]
fn local_yields_follow_area_quotes_core_completion_and_saved_stocks() {
    use crate::{EconomyRules, LocalYieldSource::*, ModifierKey::*, NavalRules};
    use augustus_engine::modifier::ModifierValue::*;
    let rate = |n, floor| {
        [
            (LocalTaxModifier, Permille(n)),
            (LocalSailorsModifier, Permille(n)),
            (MinLocalAutonomy, Flat(Money::from(floor))),
            (GlobalMissionaryStrength, Permille(-20)),
        ]
        .into_iter()
        .collect::<std::collections::BTreeMap<_, _>>()
    };
    let initial = map(false, 500)
        .with_economy_rules(EconomyRules {
            local_yields: [
                (
                    City,
                    [
                        (LocalTaxModifier, Permille(250)),
                        (LocalSailorsModifier, Permille(250)),
                    ]
                    .into(),
                ),
                (
                    FullCore,
                    [
                        (LocalTaxModifier, Permille(750)),
                        (LocalSailorsModifier, Permille(750)),
                    ]
                    .into(),
                ),
                (PartialCore, rate(550, 40u32)),
                (TerritoryCore, rate(350, 80)),
                (
                    TerritoryNonCore,
                    [(MinLocalAutonomy, Flat(Money::from(60)))].into(),
                ),
            ]
            .into(),
            ..Default::default()
        })
        .with_naval_rules(NavalRules {
            ports: [(3, 8)].into(),
            sailors_per_development: 100,
            recovery_months: 10,
            ..Default::default()
        });
    let initial = initial
        .with_state_maintenance(
            maintenance::StateMaintenanceRules::default(),
            100,
            (1..=10).map(|i| (i, [i, 0])).collect(),
        )
        .unwrap();
    let maintenance = initial.monthly_state_maintenance("AAA").unwrap();
    let mut w = initial.clone();
    let mut sim = Simulation::new(day(1));
    let check = |w: &World, autonomy, tax, available, capacity, strength: i64| {
        assert_eq!(w.province_effective_autonomy_milli(3), Some(autonomy));
        assert_eq!(w.province_annual_tax(3), Some(Money::new(tax, 1)));
        assert_eq!(w.sailors("AAA"), (available, capacity));
        assert_eq!(
            w.province_trade_power(3).unwrap().effective_autonomy_milli,
            autonomy
        );
        assert_eq!(
            w.province_modifier_breakdown(3, GlobalMissionaryStrength)
                .unwrap()
                .permille_total,
            20 + strength
        );
    };
    check(&w, 12_000, 44, 880, 880, 0);
    let quote = w.quote_area_status("AAA", "bay", false, day(1)).unwrap();
    assert_eq!(
        quote
            .provinces
            .iter()
            .map(|p| p.autonomy_after_milli)
            .collect::<Vec<_>>(),
        [80_000, 60_000]
    );
    change(&mut w, "bay", false, day(1));
    assert!(w.monthly_state_maintenance("AAA").unwrap() < maintenance);
    check(&w, 80_000, 6, 120, 120, -20);
    assert_eq!(w.province_annual_tax(4), Some(Money::new(5, 1)));
    change(&mut w, "bay", true, day(1));
    assert_eq!(w.monthly_state_maintenance("AAA").unwrap(), maintenance);
    check(&w, 40_000, 24, 120, 480, -20);
    let expected = w.quote_upgrade_core("AAA", 3, day(1)).unwrap();
    w.execute(
        Command::UpgradeCore {
            country: "AAA".into(),
            expected,
        },
        day(1),
    )
    .unwrap();
    let mut restored = SavedGame::capture(&w, &sim, "AAA")
        .restore(&initial)
        .unwrap()
        .world;
    check(&restored, 40_000, 24, 120, 480, -20);
    sim.advance_days(&mut restored, 31, Some("AAA"));
    assert_eq!(restored.core_grade("AAA", 3), Some(Full));
    // The month recovers 48 against the partial core before the upgrade completes.
    check(&restored, 12_000, 44, 168, 880, 0);
}
