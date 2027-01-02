// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::{
    SavedGame, SubjectKind,
    lockstep::{Host, Proposal},
    script::{DecisionDef, DiplomaticActionScript, EffectStmt as E, ScopeRef, TriggerExpr},
};

fn subject_world(overlord: &str, kind: SubjectKind) -> World {
    let w = frontier();
    let mut d = w.diplomacy().clone();
    d.add_subject(overlord, "CCC", kind);
    w.with_diplomacy(d)
}

fn agitate(w: &mut World) {
    let order = w
        .quote_covert("AAA", "CCC", K::AgitateForLiberty, S::None, day(1))
        .unwrap();
    w.execute_covert("AAA", &order, day(1), None).unwrap();
    month_start(w, 2);
    assert_eq!(w.diplomacy().subject("CCC").unwrap().liberty_delta, 1);
}

fn decision(w: &World, effects: Vec<E>) -> World {
    let mut catalog = w.script_catalog().clone();
    catalog.decisions.insert(
        "change".into(),
        DecisionDef {
            id: "change".into(),
            title_key: String::new(),
            desc_key: String::new(),
            major: false,
            potential: TriggerExpr::Always(true),
            allow: TriggerExpr::Always(true),
            effect: effects,
            ai_will_do: Default::default(),
        },
    );
    w.clone().with_script_catalog(catalog)
}

fn enact(country: &str) -> Command {
    Command::EnactDecision {
        country: country.into(),
        decision_id: "change".into(),
    }
}

fn cede(id: u32, country: &str) -> E {
    E::Scope(
        ScopeRef::ProvinceId(id),
        vec![E::CedeProvince(ScopeRef::CountryTag(country.into()))],
    )
}

#[test]
fn release_subject_restores_both_saves_before_advancing() {
    let opening = subject_world("BBB", SubjectKind::Vassal);
    let mut w = opening.clone();
    agitate(&mut w);
    let previous = w.capture_espionage();
    let key = NetworkKey::new("AAA", "BBB");
    let balance = w.spy_network(&key);
    let mut sim = Simulation::new(day(2));
    let mut host = Host::local(&mut w, 1, Some("BBB")).unwrap();
    SavedGame::capture(&w, &sim, "BBB")
        .restore(&opening)
        .unwrap();
    host.checkpoint(&w, &sim)
        .unwrap()
        .restore(&opening, 8)
        .unwrap();
    host.submit(
        1,
        Proposal {
            seat: 1,
            generation: 1,
            sequence: 1,
            command: Command::ReleaseSubject {
                actor: "BBB".into(),
                target: "CCC".into(),
            },
        },
    )
    .unwrap();
    let (_, frame) = host
        .seal_local(&mut w, &mut sim, vec![], false, None)
        .unwrap();
    assert_eq!(frame.days, 0);
    assert!(frame.receipts[0].result.is_ok(), "{frame:?}");
    assert!(w.diplomacy().subject("CCC").is_none());
    assert!(
        ["AAA", "BBB", "CCC"]
            .into_iter()
            .all(|t| w.is_playable_country(t))
    );
    let save = SavedGame::capture(&w, &sim, "BBB").restore(&opening);
    let checkpoint = host.checkpoint(&w, &sim).unwrap().restore(&opening, 8);
    assert!(
        save.is_ok() && checkpoint.is_ok(),
        "save={:?}, checkpoint={:?}",
        save.as_ref().err(),
        checkpoint.as_ref().err()
    );
    for state in [&w, &save.unwrap().world, &checkpoint.unwrap().0] {
        assert_eq!(state.spy_network(&key), balance);
        assert!(state.capture_espionage().operations.is_empty());
    }
    assert_eq!(
        w.restore_espionage(previous, day(2)),
        Err(SpyError::InvalidState)
    );
}

#[test]
fn agitation_checks_the_final_overlord_without_charging_a_new_tie() {
    let mut w = subject_world("BBB", SubjectKind::Vassal);
    agitate(&mut w);
    let subject = ScopeRef::CountryTag("CCC".into());
    let release = E::Scope(subject.clone(), vec![E::GrantIndependence]);
    let mut failed = decision(
        &w,
        vec![release.clone(), E::InvalidGovernmentEffect("bad".into())],
    );
    assert!(failed.execute(enact("BBB"), day(2)).is_err());
    assert_eq!(
        failed.capture_espionage().operations,
        w.capture_espionage().operations
    );
    assert_eq!(
        failed.diplomacy().subject("CCC"),
        w.diplomacy().subject("CCC")
    );
    for ruler in ["BBB", "DDD"] {
        let mut branch = decision(
            &w,
            vec![
                release.clone(),
                E::CreateVassal(subject.clone()),
                E::Scope(subject.clone(), vec![E::AddLibertyDesire(9)]),
            ],
        );
        branch.execute(enact(ruler), day(2)).unwrap();
        let tie = branch.diplomacy().subject("CCC").unwrap();
        assert_eq!(tie.overlord, ruler);
        assert_eq!(tie.liberty_delta, 9);
        let after = branch.capture_espionage();
        if ruler == "BBB" {
            assert_eq!(after.operations, w.capture_espionage().operations);
        } else {
            assert!(after.operations.is_empty());
        }
        branch.restore_espionage(after, day(2)).unwrap();
    }
}

#[test]
fn covert_effects_publish_the_same_land_changes_as_the_command() {
    let mut w = frontier();
    let key = NetworkKey::new("AAA", "CCC");
    w.adjust_spy_network(&key, 7000).unwrap();
    let mut catalog = w.script_catalog().clone();
    catalog.diplomatic_action_scripts.insert(
        "fabricate_claim".into(),
        DiplomaticActionScript {
            effect: vec![cede(3, "DDD"), cede(6, "DDD")],
            ..Default::default()
        },
    );
    let opening = w.with_script_catalog(catalog);
    let order = opening
        .quote_covert(
            "AAA",
            "BBB",
            K::FabricateClaim,
            S::Province {
                province: 2,
                beneficiary: "AAA".into(),
            },
            day(1),
        )
        .unwrap();
    let mut wrapped = opening.clone();
    wrapped
        .execute(
            Command::CovertOrder {
                country: "AAA".into(),
                expected: order.confirmation(),
            },
            day(1),
        )
        .unwrap();
    let mut direct = opening.clone();
    direct.execute_covert("AAA", &order, day(1), None).unwrap();
    for state in [&wrapped, &direct] {
        assert!(!state.is_playable_country("CCC"));
        assert!(state.diplomacy().has_claim("AAA", 2));
        SavedGame::capture(state, &Simulation::new(day(1)), "AAA")
            .restore(&opening)
            .unwrap();
        assert_eq!(state.spy_network(&key), SpyNetwork::default());
    }
    assert_eq!(
        serde_json::to_value(wrapped.capture_espionage()).unwrap(),
        serde_json::to_value(direct.capture_espionage()).unwrap()
    );
    let mut catalog = opening.script_catalog().clone();
    let script = catalog
        .diplomatic_action_scripts
        .get_mut("fabricate_claim")
        .unwrap();
    script
        .effect
        .push(E::InvalidGovernmentEffect("late".into()));
    let mut failed = opening.clone().with_script_catalog(catalog.clone());
    assert_eq!(
        failed.execute_covert("AAA", &order, day(1), None),
        Err(SpyError::Script)
    );
    assert_eq!(failed.spy_network(&key), opening.spy_network(&key));
    assert_eq!(failed.province(3).unwrap().owner.as_deref(), Some("CCC"));
    assert!(!failed.diplomacy().has_claim("AAA", 2));

    let script = catalog
        .diplomatic_action_scripts
        .get_mut("fabricate_claim")
        .unwrap();
    script.effect = vec![cede(3, "DDD"), cede(6, "DDD"), cede(6, "CCC")];
    let mut regained = opening.clone().with_script_catalog(catalog);
    regained
        .execute_covert("AAA", &order, day(1), None)
        .unwrap();
    assert_eq!(regained.province(3).unwrap().owner.as_deref(), Some("DDD"));
    assert_eq!(regained.spy_network(&key), opening.spy_network(&key));
}

#[test]
fn independence_treaty_ends_agitation_but_white_peace_keeps_it() {
    let w = frontier().with_opening_wars(
        vec![crate::OpeningWarSpec {
            started_on: day(1),
            casus_belli: crate::CasusBelli::ColonialIndependence,
            attackers: vec![("CCC".into(), day(1))],
            defenders: vec![("BBB".into(), day(1))],
        }],
        vec![],
    );
    let mut d = w.diplomacy().clone();
    d.add_subject("BBB", "CCC", SubjectKind::Colony);
    let mut opening = w.with_diplomacy(d);
    for id in [2, 4, 5] {
        opening.set_province_controller(id, "CCC");
    }
    let mut w = opening.clone();
    let order = w
        .quote_covert("AAA", "CCC", K::AgitateForLiberty, S::None, day(1))
        .unwrap();
    w.execute_covert("AAA", &order, day(1), None).unwrap();
    let before = w.capture_espionage();
    let sim = Simulation::new(day(1));
    SavedGame::capture(&w, &sim, "CCC")
        .restore(&opening)
        .unwrap();
    let mut white = w.clone();
    white.make_peace("CCC", "BBB", &[], day(1)).unwrap();
    assert_eq!(white.capture_espionage().operations, before.operations);
    w.execute(
        Command::DemandIndependence {
            proposer: "CCC".into(),
            target: "BBB".into(),
        },
        day(1),
    )
    .unwrap();
    assert!(w.diplomacy().subject("CCC").is_none());
    assert!(!w.at_war("CCC", "BBB"));
    SavedGame::capture(&w, &sim, "CCC")
        .restore(&opening)
        .unwrap();
    assert!(w.capture_espionage().operations.is_empty());
}

#[test]
fn replacing_a_claim_beneficiary_keeps_the_incoming_identity_claims() {
    for overlap in [false, true] {
        let mut w = subject_world("AAA", SubjectKind::Vassal);
        if overlap {
            let mut d = w.diplomacy().clone();
            d.add_claim("DDD", 2);
            w = w.with_diplomacy(d);
        }
        w.set_covert_privileges(
            "AAA",
            CovertPrivileges {
                claim_states: true,
                ..Default::default()
            },
        )
        .unwrap();
        act(
            &mut w,
            K::ClaimState,
            S::Area {
                area: "plain".into(),
                beneficiary: "CCC".into(),
            },
        );
        assert!(w.diplomacy().has_claim("CCC", 2));
        assert!(w.diplomacy().has_claim("CCC", 4));
        let mut branch = decision(
            &w,
            vec![cede(3, "DDD"), cede(6, "DDD"), E::ChangeTag("CCC".into())],
        );
        let opening = branch.clone();
        let sim = Simulation::new(day(1));
        SavedGame::capture(&branch, &sim, "DDD")
            .restore(&opening)
            .unwrap();
        branch.execute(enact("DDD"), day(1)).unwrap();
        assert!(branch.was_tag("CCC", "DDD"));
        assert_eq!(branch.diplomacy().has_claim("CCC", 2), overlap);
        assert!(!branch.diplomacy().has_claim("CCC", 4));
        SavedGame::capture(&branch, &sim, "CCC")
            .restore(&opening)
            .unwrap();
        assert!(branch.capture_espionage().operations.is_empty());
    }
}

#[test]
fn replacing_the_agitator_settles_only_the_old_identity() {
    let mut w = subject_world("BBB", SubjectKind::Vassal);
    agitate(&mut w);
    let mut temporary = decision(&w, vec![cede(1, "DDD"), cede(1, "AAA")]);
    temporary.execute(enact("DDD"), day(2)).unwrap();
    assert_eq!(
        temporary.capture_espionage().operations,
        w.capture_espionage().operations
    );
    assert_eq!(
        temporary.diplomacy().subject("CCC").unwrap().liberty_delta,
        1
    );
    let mut branch = decision(&w, vec![cede(1, "DDD"), E::ChangeTag("AAA".into())]);
    branch.execute(enact("DDD"), day(2)).unwrap();
    assert!(branch.was_tag("AAA", "DDD"));
    assert!(branch.capture_espionage().operations.is_empty());
    assert_eq!(branch.diplomacy().subject("CCC").unwrap().liberty_delta, 0);
}

#[test]
fn agitation_replacement_uses_the_original_tie_and_rolls_back_with_the_decision() {
    let mut w = subject_world("BBB", SubjectKind::Vassal);
    agitate(&mut w);
    let subject = ScopeRef::CountryTag("CCC".into());
    let change = E::ChangeTag("AAA".into());
    let bonus = E::Scope(subject.clone(), vec![E::AddLibertyDesire(7)]);
    let mut failed = decision(
        &w,
        vec![
            cede(1, "DDD"),
            change.clone(),
            E::InvalidGovernmentEffect("late".into()),
        ],
    );
    assert!(failed.execute(enact("DDD"), day(2)).is_err());
    assert_eq!(
        failed.capture_espionage().operations,
        w.capture_espionage().operations
    );
    assert_eq!(
        failed.diplomacy().subject("CCC"),
        w.diplomacy().subject("CCC")
    );
    assert!(failed.identity_events().is_empty());

    let mut other = decision(
        &w,
        vec![
            E::Scope(subject.clone(), vec![E::GrantIndependence]),
            E::CreateVassal(subject),
            bonus.clone(),
            cede(1, "DDD"),
            change.clone(),
        ],
    );
    other.execute(enact("DDD"), day(2)).unwrap();
    let tie = other.diplomacy().subject("CCC").unwrap();
    assert_eq!(tie.overlord, "AAA");
    assert_eq!(tie.liberty_delta, 7);
    assert!(other.capture_espionage().operations.is_empty());

    let mut same = decision(&w, vec![bonus, cede(1, "DDD"), change]);
    same.execute(enact("DDD"), day(2)).unwrap();
    assert_eq!(same.diplomacy().subject("CCC").unwrap().liberty_delta, 7);
    assert!(same.capture_espionage().operations.is_empty());

    let mut migrated = decision(
        &w,
        vec![cede(7, "AAA"), cede(8, "AAA"), E::ChangeTag("DDD".into())],
    );
    migrated.execute(enact("AAA"), day(2)).unwrap();
    let snapshot = migrated.capture_espionage();
    assert_eq!(snapshot.operations.len(), 1);
    assert_eq!(snapshot.operations[0].actor, "DDD");
    assert_eq!(
        migrated.diplomacy().subject("CCC").unwrap().liberty_delta,
        1
    );
    migrated.restore_espionage(snapshot, day(2)).unwrap();
}

#[path = "espionage_closure.rs"]
mod closure;
