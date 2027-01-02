// SPDX-License-Identifier: GPL-3.0-only
use super::*;
use crate::script::{
    EffectStmt as E, EventDef, HookAction as A, ScopeKind, ScopeRef, ScriptCatalog, TriggerExpr,
};
use crate::world::trade::test_fixtures::military_rules;
use crate::{Country, Development, OpeningWarSpec, Province};

fn date() -> GameDate {
    GameDate::new(1500, 1, 1).unwrap()
}

fn war() -> World {
    let mut a = Country::new("AAA");
    a.capital = Some(1);
    a.monarch_power.dip = 100;
    let mut b = Country::new("BBB");
    b.capital = Some(3);
    let mut ally = Country::new("CCC");
    ally.capital = Some(5);
    let land = |tag: &str| {
        let mut p = Province::new(ProvinceKind::Land);
        p.owner = Some(tag.into());
        p.controller = Some("AAA".into());
        p.development = Development {
            tax: Some(2),
            production: Some(1),
            manpower: Some(1),
        };
        p.cores.insert(tag.into());
        p
    };
    let mut catalog = ScriptCatalog::default();
    for (hook, flag, from) in [
        (OnAction::WarWon, "won", "defeated"),
        (OnAction::WarLost, "lost", "victor"),
    ] {
        catalog.on_actions.insert(
            hook.key().into(),
            vec![A::Effects(vec![
                E::SetCountryFlag(flag.into()),
                E::Scope(ScopeRef::From, vec![E::SetCountryFlag(from.into())]),
            ])],
        );
    }
    catalog.on_actions.insert(
        OnAction::ProvinceOwnerChange.key().into(),
        vec![A::Effects(vec![
            E::SetProvinceFlag("ceded".into()),
            E::Scope(ScopeRef::From, vec![E::SetCountryFlag("old".into())]),
            E::Scope(ScopeRef::Owner, vec![E::SetCountryFlag("new".into())]),
        ])],
    );
    World::new(
        [a, b, ally],
        [
            (1, land("AAA")),
            (2, land("BBB")),
            (3, land("BBB")),
            (4, land("CCC")),
            (5, land("CCC")),
        ]
        .into(),
        1..=5,
        [],
        military_rules(),
        [],
    )
    .unwrap()
    .with_script_catalog(catalog)
    .with_opening_wars(
        vec![OpeningWarSpec {
            started_on: date(),
            casus_belli: CasusBelli::NoCb,
            attackers: vec![("AAA".into(), date())],
            defenders: vec![("BBB".into(), date()), ("CCC".into(), date())],
        }],
        vec![],
    )
}

#[test]
fn white_peace_skips_unused_loan_amount_after_validating_terms() {
    let market = |loan_size_per_dev| {
        war().with_economy_rules(crate::EconomyRules {
            loan_size_per_dev,
            min_loan_size: Money::ONE,
            ..Default::default()
        })
    };
    let normal = market(Money::from(10));
    let extreme = market(Money::MAX);
    let quote = |w: &World, provinces: &[u32], loans| {
        w.quote_peace_with_ducats("AAA", "BBB", provinces, loans, date())
    };
    let white = quote(&extreme, &[], 0).unwrap();
    assert!(white.white_peace && white.accepted);
    assert_eq!(white.ducats, Money::ZERO);
    assert_eq!(
        white,
        normal.quote_peace("AAA", "BBB", &[], date()).unwrap()
    );
    // BBB 的两个省各有四点发展度。
    assert_eq!(quote(&normal, &[], 1).unwrap().ducats, Money::from(80));
    let over = extreme.diplomacy_rules().peace.max_ducats_loans + 1;
    assert_eq!(quote(&extreme, &[1], over), Err(PeaceError::NotCession));
    assert_eq!(
        quote(&extreme, &[], over),
        Err(PeaceError::InvalidDucatsLoans { ducats_loans: over })
    );
}

#[test]
fn controlled_demands_follow_same_day_occupation_and_match_the_full_sheet() {
    let mut w = war();
    let check = |w: &World, expected: &[u32]| {
        let sheet = w.peace_sheet("AAA", "BBB", date()).unwrap();
        let costs = w.controlled_demands("AAA", "BBB", date()).unwrap();
        assert_eq!(
            costs.iter().map(|row| row.province).collect::<Vec<_>>(),
            expected
        );
        assert_eq!(
            costs,
            sheet
                .provinces
                .into_iter()
                .filter(|row| row.controlled_by_offerer)
                .collect::<Vec<_>>()
        );
        let white = w.quote_peace("AAA", "BBB", &[], date()).unwrap();
        assert_eq!(white.score_milli, sheet.score.total_milli);
        assert_eq!(white, sheet.white_peace);
        assert_eq!(white.ducats, Money::ZERO);
        assert!(white.ae_impacts.is_empty());
    };
    check(&w, &[2, 3]);
    w.set_province_controller(2, "CCC");
    check(&w, &[3]);
    w.set_province_controller(3, "BBB");
    check(&w, &[]);
    w.set_province_controller(2, "AAA");
    w.set_province_controller(3, "AAA");
    check(&w, &[2, 3]);
    w.make_peace("AAA", "BBB", &[2], date()).unwrap();
    assert_eq!(w.province(2).unwrap().owner.as_deref(), Some("AAA"));
    assert_eq!(
        w.quote_peace("AAA", "BBB", &[], date()),
        Err(PeaceError::NotAtWar)
    );
}

#[test]
fn war_hooks_bind_both_signers_and_skip_white_peace() {
    let mut w = war();
    let mut white = w.clone();
    white.make_peace("AAA", "BBB", &[], date()).unwrap();
    assert!(white.script_state.country_flags.is_empty());
    w.make_peace("AAA", "BBB", &[2], date()).unwrap();
    let flags = &w.script_state.country_flags;
    assert!(flags.get("AAA").unwrap().contains("won"));
    assert!(flags.get("AAA").unwrap().contains("victor"));
    assert!(flags.get("BBB").unwrap().contains("lost"));
    assert!(flags.get("BBB").unwrap().contains("defeated"));
}

#[test]
fn owner_hooks_ignore_occupation_and_bind_previous_owner() {
    let mut w = war();
    w.set_province_controller(2, "BBB");
    w.set_province_controller(2, "AAA");
    assert!(w.script_state.province_flags.is_empty());
    w.make_peace("AAA", "BBB", &[2], date()).unwrap();
    assert!(w.script_state.province_flags[&2].contains("ceded"));
    assert_eq!(w.script_state.province_flags.len(), 1);
    assert!(
        w.script_state
            .country_flags
            .get("BBB")
            .unwrap()
            .contains("old")
    );
    assert!(
        w.script_state
            .country_flags
            .get("AAA")
            .unwrap()
            .contains("new")
    );
}

#[test]
fn random_hooks_draw_once_and_failed_peace_discards_draw_and_notifications() {
    let mut w = war();
    let cat = std::sync::Arc::make_mut(&mut w.script_catalog);
    for id in ["a", "b"] {
        cat.events.insert(
            id.into(),
            EventDef {
                id: id.into(),
                kind: ScopeKind::Country,
                title_key: id.into(),
                desc_key: id.into(),
                picture_key: None,
                trigger: TriggerExpr::Always(true),
                mtth: None,
                is_triggered_only: true,
                fire_only_once: true,
                hidden: true,
                immediate: vec![],
                options: vec![],
                after: vec![],
            },
        );
    }
    cat.on_actions.insert(
        "on_war_won".into(),
        vec![A::RandomEvents(vec![(5, "a".into()), (5, "b".into())])],
    );
    let mut empty = w.clone();
    std::sync::Arc::make_mut(&mut empty.script_catalog)
        .on_actions
        .insert(
            "on_war_won".into(),
            vec![A::RandomEvents(vec![(1, "0".into()), (0, "a".into())])],
        );
    empty.make_peace("AAA", "BBB", &[2], date()).unwrap();
    assert!(empty.script_state.fired_unique_events.is_empty());
    let mut replay = w.clone();
    let mut fail = w.clone();
    let mut expected = w.script_state.rng.clone();
    expected.next_u64();
    let mut sink = EventSink::for_commit();
    let sign = |world: &mut World, s: &mut EventSink| {
        world.make_peace_observed(
            None,
            ("AAA", "BBB"),
            &[],
            PeaceTerms {
                provinces: &[2],
                ..Default::default()
            },
            (date(), None),
            Some(s),
        )
    };
    sign(&mut w, &mut sink).unwrap();
    assert_eq!(
        sink.drain()
            .filter(|e| matches!(e.kind, EventKind::ScriptEventFired { .. }))
            .count(),
        1
    );
    replay.make_peace("AAA", "BBB", &[2], date()).unwrap();
    assert_eq!(
        serde_json::to_value(&*w.script_state).unwrap(),
        serde_json::to_value(&*replay.script_state).unwrap()
    );
    assert_eq!(w.script_state.rng.clone().next_u64(), expected.next_u64());
    let before = fail.script_state.clone();
    std::sync::Arc::make_mut(&mut fail.script_catalog)
        .on_actions
        .insert(
            "on_war_lost".into(),
            vec![A::Effects(vec![E::InvalidGovernmentEffect(
                "broken".into(),
            )])],
        );
    assert!(sign(&mut fail, &mut sink).is_err());
    assert_eq!(
        serde_json::to_value(&*fail.script_state).unwrap(),
        serde_json::to_value(&*before).unwrap()
    );
    assert_eq!(fail.province(2).unwrap().owner.as_deref(), Some("BBB"));
    assert!(fail.quote_peace("AAA", "BBB", &[2], date()).is_ok());
    assert_eq!(sink.drain().count(), 0);
}

#[test]
fn separate_peace_uses_only_the_exiting_pair_hooks() {
    let mut w = war();
    let cat = std::sync::Arc::make_mut(&mut w.script_catalog);
    cat.on_actions.insert(
        "on_separate_war_won".into(),
        vec![A::Effects(vec![E::SetCountryFlag("separate".into())])],
    );
    cat.on_actions.insert(
        "on_separate_war_lost".into(),
        vec![A::Effects(vec![E::SetCountryFlag("exit".into())])],
    );
    w.make_peace("AAA", "CCC", &[4], date()).unwrap();
    assert!(w.at_war("AAA", "BBB"));
    assert!(!w.at_war("AAA", "CCC"));
    let flags = &w.script_state.country_flags;
    assert!(flags.get("AAA").unwrap().contains("separate"));
    assert!(!flags.get("AAA").unwrap().contains("won"));
    assert!(flags.get("CCC").unwrap().contains("exit"));
    assert!(flags.get("BBB").is_none());
}

#[test]
fn unknown_owner_condition_neither_blocks_cession_nor_pays_the_else_arm() {
    let mut w = war();
    let cat = std::sync::Arc::make_mut(&mut w.script_catalog);
    cat.on_actions
        .get_mut("on_province_owner_change")
        .unwrap()
        .push(A::Effects(vec![E::If {
            branches: vec![(
                TriggerExpr::HasOwnerCulture,
                vec![E::InvalidGovernmentEffect("unavailable".into())],
            )],
            otherwise: vec![E::SetProvinceFlag("fallback".into())],
        }]));
    w.make_peace("AAA", "BBB", &[2], date()).unwrap();
    assert!(!w.script_state.province_flags[&2].contains("fallback"));
}

#[test]
fn peace_prices_match_battle_details_for_both_sides_and_separate_exits() {
    let mut w = war();
    for (id, tag) in [(2, "BBB"), (3, "BBB"), (4, "CCC"), (5, "CCC")] {
        w.set_province_controller(id, tag);
    }
    let war = w.war_state.active.get_mut(&1).unwrap();
    war.capital_score_milli = 400;
    // 第三国只在第一场以败方出现，第二场只列为参战者，末场不参与。
    for (province, milli, loser, participant) in [
        (4, 30000, "CCC", "AAA"),
        (5, 20000, "BBB", "CCC"),
        (3, -18000, "AAA", "BBB"),
    ] {
        war.record_battle(BattleScore::new(
            province,
            date(),
            milli,
            loser.into(),
            50,
            [participant.into()].into(),
        ));
    }
    for (from, to, sign) in [("AAA", "BBB", 1_i64), ("BBB", "AAA", -1)] {
        let full = w.war_score(from, 1).unwrap();
        assert_eq!(full.battle_unclamped_milli, sign * 32000);
        assert_eq!(full.goal_milli, sign * 400);
        assert_eq!(
            full.battles.iter().map(|b| b.province).collect::<Vec<_>>(),
            [4, 5, 3]
        );
        assert_eq!(
            w.quote_peace(from, to, &[], date()).unwrap().score_milli,
            full.total_milli
        );
    }
    for (from, to, sign) in [("AAA", "CCC", 1_i64), ("CCC", "AAA", -1)] {
        let sheet = w.peace_treaty_sheet(from, to, date()).unwrap();
        assert_eq!(sheet.score.goal_milli, 0);
        assert_eq!(sheet.score.battle_unclamped_milli, sign * 50000);
        assert_eq!(sheet.score.battle_milli, clamp_battle_milli(sign * 50000));
        assert_eq!(
            sheet
                .score
                .battles
                .iter()
                .map(|b| (b.loser.as_str(), b.milli))
                .collect::<Vec<_>>(),
            [("CCC", sign * 30000), ("BBB", sign * 20000)]
        );
        assert_eq!(sheet.white_peace.score_milli, sheet.score.total_milli);
    }
}

#[test]
fn landless_spies_restore_immediately_after_a_zero_day_peace_frame() {
    use crate::{
        Command, DiplomatTask, SavedGame, Simulation,
        SpyMission::{BuildSpyNetwork, Counterespionage},
        espionage::{NetworkKey, SpyError},
        lockstep::{Host, Proposal},
    };

    let opening = war().with_visibility_map([(1, 2), (1, 3), (2, 4), (3, 5)], BTreeMap::new());
    let mut w = opening.clone();
    let mut sim = Simulation::new(date());
    let mut host = Host::local(&mut w, 1, Some("AAA")).unwrap();
    let mut posted = Vec::new();
    for (actor, target, mission) in [
        ("AAA", "BBB", BuildSpyNetwork),
        ("BBB", "AAA", BuildSpyNetwork),
        ("CCC", "BBB", Counterespionage),
    ] {
        let slot = w.start_spy_mission(actor, target, mission, date()).unwrap();
        posted.push((actor, slot));
    }
    let other = NetworkKey::new("CCC", "AAA");
    w.adjust_spy_network(&other, 8000).unwrap();
    w.adjust_spy_network(&NetworkKey::new("BBB", "CCC"), 5000)
        .unwrap();
    let before = w.capture_espionage();
    let old = w.clone();
    SavedGame::capture(&w, &sim, "AAA")
        .restore(&opening)
        .unwrap();
    host.submit(
        1,
        Proposal {
            seat: 1,
            generation: 1,
            sequence: 1,
            command: Command::MakePeace {
                proposer: "AAA".into(),
                target: "BBB".into(),
                provinces: vec![2, 3],
            },
        },
    )
    .unwrap();
    let (_, out) = host
        .seal_local(&mut w, &mut sim, vec![], false, None)
        .unwrap();
    assert_eq!(out.days, 0);
    assert!(out.receipts[0].result.is_ok(), "{out:?}");
    assert!(!w.is_playable_country("BBB"));
    let save = SavedGame::capture(&w, &sim, "AAA").restore(&opening);
    let checkpoint = host.checkpoint(&w, &sim).unwrap().restore(&opening, 8);
    assert!(
        save.is_ok() && checkpoint.is_ok(),
        "save={:?}, checkpoint={:?}",
        save.as_ref().err(),
        checkpoint.as_ref().err()
    );
    let (mut replica, mut replay, _) = checkpoint.unwrap();
    let mut resumed = save.unwrap();
    for state in [&w, &resumed.world, &replica] {
        let after = state.capture_espionage();
        assert_eq!(after.networks.len(), 1);
        assert_eq!(after.networks[0].key, other);
        assert_eq!(state.spy_network(&other), old.spy_network(&other));
        assert!(after.assignments.is_empty());
        assert_eq!(
            serde_json::to_value(after.streams).unwrap(),
            serde_json::to_value(&before.streams).unwrap()
        );
        for &(actor, slot) in &posted {
            assert_eq!(
                state.diplomacy.diplomat_pool(actor).tasks()[slot],
                DiplomatTask::Returning {
                    arrives_on: date()
                        .checked_add_days(crate::DIPLOMAT_RETURN_DAYS)
                        .unwrap(),
                }
            );
        }
    }
    assert_eq!(old.capture_espionage().assignments.len(), 3);
    let mut only_assignment = before.clone();
    only_assignment.networks.clear();
    only_assignment
        .assignments
        .retain(|row| row.assignment.mission == Counterespionage);
    only_assignment.assignments[0].slot = 1;
    assert_eq!(
        w.restore_espionage(only_assignment, date()),
        Err(SpyError::InvalidState)
    );
    assert_eq!(
        w.restore_espionage(before, date()),
        Err(SpyError::InvalidState)
    );
    let mut expected = None;
    for (state, clock) in [
        (&mut w, &mut sim),
        (&mut replica, &mut replay),
        (&mut resumed.world, &mut resumed.simulation),
    ] {
        clock.advance_days(state, 31, None);
        assert_eq!(clock.clock().date(), date().checked_add_months(1).unwrap());
        for &(actor, slot) in &posted {
            assert_eq!(
                state.diplomacy.diplomat_pool(actor).tasks()[slot],
                DiplomatTask::Idle
            );
        }
        let espionage = serde_json::to_value(state.capture_espionage()).unwrap();
        assert_eq!(
            expected.get_or_insert_with(|| espionage.clone()),
            &espionage
        );
        SavedGame::capture(state, clock, "AAA")
            .restore(&opening)
            .unwrap();
    }
}

#[test]
fn landless_spies_require_final_ownership_and_a_successful_treaty() {
    use crate::{SpyMission::BuildSpyNetwork, espionage::NetworkKey};
    let mut w = war().with_visibility_map([(1, 2), (1, 3)], BTreeMap::new());
    let key = NetworkKey::new("AAA", "BBB");
    w.start_spy_mission("AAA", "BBB", BuildSpyNetwork, date())
        .unwrap();
    w.adjust_spy_network(&key, 15000).unwrap();
    let before = serde_json::to_value(w.capture_espionage()).unwrap();
    w.set_province_controller(2, "BBB");
    w.set_province_controller(2, "AAA");
    assert_eq!(serde_json::to_value(w.capture_espionage()).unwrap(), before);
    let mut partial = w.clone();
    partial.make_peace("AAA", "BBB", &[2], date()).unwrap();
    assert_eq!(
        serde_json::to_value(partial.capture_espionage()).unwrap(),
        before
    );
    let mut failed = w.clone();
    std::sync::Arc::make_mut(&mut failed.script_catalog)
        .on_actions
        .insert(
            OnAction::WarLost.key().into(),
            vec![A::Effects(vec![E::InvalidGovernmentEffect(
                "broken".into(),
            )])],
        );
    assert!(failed.make_peace("AAA", "BBB", &[2, 3], date()).is_err());
    assert_eq!(failed.province(3).unwrap().owner.as_deref(), Some("BBB"));
    assert_eq!(
        serde_json::to_value(failed.capture_espionage()).unwrap(),
        before
    );
    let mut direct = w.with_script_catalog(ScriptCatalog::default());
    direct.make_peace("AAA", "BBB", &[2, 3], date()).unwrap();
    assert!(direct.capture_espionage().networks.is_empty());
    assert!(direct.capture_espionage().assignments.is_empty());
}

#[test]
fn peace_ends_only_infiltration_bound_to_departing_enemies() {
    use crate::{
        SavedGame, Simulation,
        espionage::{CovertKind, CovertSelection, NetworkKey, SpyError},
    };
    let mut opening = war().with_visibility_map([(1, 2), (1, 4), (2, 4)], BTreeMap::new());
    for tag in ["AAA", "BBB"] {
        opening.country_mut(tag).unwrap().dip_tech = Some(30);
    }
    let mut w = opening.clone();
    let mut ids = Vec::new();
    for (actor, target) in [("AAA", "BBB"), ("AAA", "CCC"), ("BBB", "CCC")] {
        w.adjust_spy_network(&NetworkKey::new(actor, target), 100_000)
            .unwrap();
        let order = w
            .quote_covert(
                actor,
                target,
                CovertKind::InfiltrateAdministration,
                CovertSelection::None,
                date(),
            )
            .unwrap();
        ids.push(w.execute_covert(actor, &order, date(), None).unwrap());
    }
    let before = w.capture_espionage();
    let mut fail = w.clone();
    std::sync::Arc::make_mut(&mut fail.script_catalog)
        .on_actions
        .insert(
            OnAction::SeparateWarLost.key().into(),
            vec![A::Effects(vec![E::InvalidGovernmentEffect(
                "broken".into(),
            )])],
        );
    assert!(fail.make_peace("AAA", "CCC", &[4], date()).is_err());
    assert_eq!(fail.capture_espionage().operations, before.operations);
    assert!(fail.at_war("AAA", "CCC"));

    let restore = |state: &World| {
        SavedGame::capture(state, &Simulation::new(date()), "AAA")
            .restore(&opening)
            .unwrap()
            .world
    };
    let active = |state: &World| {
        state
            .capture_espionage()
            .operations
            .into_iter()
            .map(|op| op.id)
            .collect::<Vec<_>>()
    };
    assert_eq!(active(&restore(&w)), ids);
    let mut white = w.clone();
    white.make_peace("AAA", "BBB", &[], date()).unwrap();
    assert_eq!(active(&restore(&white)), vec![ids[2]]);
    assert_eq!(
        white.restore_espionage(before, date()),
        Err(SpyError::InvalidState)
    );
    w.make_peace("AAA", "CCC", &[4], date()).unwrap();
    assert!(w.at_war("AAA", "BBB"));
    assert!(!w.at_war("AAA", "CCC"));
    assert_eq!(active(&restore(&w)), vec![ids[0], ids[2]]);
    w.make_peace(
        "AAA",
        "BBB",
        &[],
        date()
            .checked_add_days(crate::DIPLOMAT_RETURN_DAYS)
            .unwrap(),
    )
    .unwrap();
    assert_eq!(active(&w), vec![ids[2]]);
}
