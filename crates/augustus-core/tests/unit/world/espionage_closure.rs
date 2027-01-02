// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::espionage::CovertEffect;

fn check_restores(w: &World, content: &World, player: &str, date: GameDate) {
    let mut live = w.clone();
    let sim = Simulation::new(date);
    let host = Host::local(&mut live, 1, Some(player)).unwrap();
    let save = SavedGame::capture(&live, &sim, player).restore(content);
    let checkpoint = host.checkpoint(&live, &sim).unwrap().restore(content, 8);
    assert!(
        save.is_ok() && checkpoint.is_ok(),
        "save={:?}, checkpoint={:?}",
        save.as_ref().err(),
        checkpoint.as_ref().err()
    );
    for restored in [&save.unwrap().world, &checkpoint.unwrap().0] {
        assert_eq!(
            restored.capture_espionage().operations,
            w.capture_espionage().operations
        );
        assert_eq!(
            restored.diplomacy().claims("CCC"),
            w.diplomacy().claims("CCC")
        );
        assert_eq!(
            restored.diplomacy().claims("AAA"),
            w.diplomacy().claims("AAA")
        );
    }
}

fn paid_area(w: &mut World) {
    w.set_covert_privileges(
        "AAA",
        CovertPrivileges {
            claim_states: true,
            ..Default::default()
        },
    )
    .unwrap();
    act(
        w,
        K::ClaimState,
        S::Area {
            area: "plain".into(),
            beneficiary: "CCC".into(),
        },
    );
    for p in [2, 4] {
        assert!(w.diplomacy().has_claim("CCC", p));
    }
}

fn paid_province() -> World {
    let mut w = frontier();
    w.execute(
        Command::FabricateClaim {
            country: "AAA".into(),
            target: "BBB".into(),
            province: 2,
        },
        day(1),
    )
    .unwrap();
    assert!(w.diplomacy().has_claim("AAA", 2));
    assert_eq!(
        w.spy_network(&NetworkKey::new("AAA", "BBB")).balance_milli,
        80_000
    );
    w
}

#[test]
fn removing_the_last_paid_claim_restores_immediately_and_rejects_the_old_operation() {
    let w = paid_province();
    let mut live = decision(&w, vec![E::RemoveClaim(ScopeRef::ProvinceId(2))]);
    let opening = live.clone();
    let before = live.capture_espionage();
    check_restores(&live, &opening, "AAA", day(1));
    live.execute(enact("AAA"), day(1)).unwrap();
    assert!(!live.diplomacy().has_claim("AAA", 2));
    check_restores(&live, &opening, "AAA", day(1));
    assert!(live.capture_espionage().operations.is_empty());
    assert_eq!(
        live.restore_espionage(before, day(1)),
        Err(SpyError::InvalidState)
    );
    assert!(live.capture_espionage().operations.is_empty());
}

#[test]
fn removing_one_area_claim_preserves_the_other_provinces_deadline_and_cost() {
    let mut w = subject_world("AAA", SubjectKind::Vassal);
    paid_area(&mut w);
    let mut expected = w.capture_espionage().operations;
    let CovertEffect::Claims { provinces, .. } = &mut expected[0].effect else {
        unreachable!()
    };
    provinces.retain(|p| *p != 2);
    let mut live = decision(&w, vec![E::RemoveClaim(ScopeRef::ProvinceId(2))]);
    let opening = live.clone();
    check_restores(&live, &opening, "AAA", day(1));
    live.execute(enact("CCC"), day(1)).unwrap();
    assert!(!live.diplomacy().has_claim("CCC", 2));
    assert!(live.diplomacy().has_claim("CCC", 4));
    check_restores(&live, &opening, "AAA", day(1));
    assert_eq!(live.capture_espionage().operations, expected);
}

#[test]
fn claim_removal_is_reviewed_after_the_complete_decision() {
    let w = paid_province();
    let remove = E::RemoveClaim(ScopeRef::ProvinceId(2));
    let mut failed = decision(
        &w,
        vec![remove.clone(), E::InvalidGovernmentEffect("late".into())],
    );
    assert!(failed.execute(enact("AAA"), day(1)).is_err());
    assert!(failed.diplomacy().has_claim("AAA", 2));
    assert_eq!(
        failed.capture_espionage().operations,
        w.capture_espionage().operations
    );
    let mut restored = decision(&w, vec![remove, E::AddClaim(ScopeRef::ProvinceId(2))]);
    restored.execute(enact("AAA"), day(1)).unwrap();
    assert!(restored.diplomacy().has_claim("AAA", 2));
    assert_eq!(
        restored.capture_espionage().operations,
        w.capture_espionage().operations
    );
}

#[test]
fn renouncing_paid_claims_in_a_treaty_closes_the_operation() {
    let mut w = paid_province().with_opening_wars(
        vec![crate::OpeningWarSpec {
            started_on: day(1),
            casus_belli: crate::CasusBelli::NoCb,
            attackers: vec![("BBB".into(), day(1))],
            defenders: vec![("AAA".into(), day(1))],
        }],
        vec![],
    );
    w.set_province_controller(1, "BBB");
    let opening = w.clone();
    check_restores(&w, &opening, "BBB", day(1));
    let war_id = w.war_between("BBB", "AAA").unwrap().id();
    w.execute(
        Command::NegotiatePeace {
            war_id,
            proposer: "BBB".into(),
            target: "AAA".into(),
            offer: false,
            provinces: vec![],
            ducats_loans: 0,
            annul_alliances: vec![],
            return_cores: vec![],
            special_terms: vec!["po_give_up_claim".into()],
        },
        day(1),
    )
    .unwrap();
    assert!(!w.at_war("BBB", "AAA"));
    assert!(!w.diplomacy().has_claim("AAA", 2));
    check_restores(&w, &opening, "BBB", day(1));
    assert!(w.capture_espionage().operations.is_empty());
}

fn compare_claim_exit(w: &World, lost: &str, incoming: &str, provinces: &[u32]) {
    let mut effects: Vec<_> = provinces.iter().map(|&id| cede(id, incoming)).collect();
    let mut extinct = decision(w, effects.clone());
    extinct.execute(enact(incoming), day(1)).unwrap();
    assert!(!extinct.is_playable_country(lost));
    assert!(extinct.capture_espionage().operations.is_empty());
    assert!(!extinct.diplomacy().has_claim("CCC", 2));
    assert!(!extinct.diplomacy().has_claim("CCC", 4));

    effects.push(E::ChangeTag(lost.into()));
    let mut replaced = decision(w, effects);
    replaced.execute(enact(incoming), day(1)).unwrap();
    assert!(replaced.was_tag(lost, incoming));
    assert!(replaced.capture_espionage().operations.is_empty());
    assert!(!replaced.diplomacy().has_claim("CCC", 2));
    assert!(!replaced.diplomacy().has_claim("CCC", 4));
}

#[test]
fn replacing_the_paying_country_closes_third_party_claims() {
    let mut w = subject_world("AAA", SubjectKind::Vassal);
    paid_area(&mut w);
    compare_claim_exit(&w, "AAA", "DDD", &[1]);
}

fn separate_claim_host() -> World {
    let mut w = subject_world("AAA", SubjectKind::Vassal);
    let mut diplomacy = w.diplomacy().clone();
    diplomacy.add_subject("DDD", "BBB", SubjectKind::Vassal);
    w = w.with_diplomacy(diplomacy);
    w.adjust_spy_network(&NetworkKey::new("AAA", "DDD"), 100_000)
        .unwrap();
    paid_area(&mut w);
    assert_eq!(w.capture_espionage().operations[0].host, "DDD");
    w
}

#[test]
fn replacing_only_the_claim_target_closes_third_party_claims() {
    compare_claim_exit(&separate_claim_host(), "BBB", "AAA", &[2, 4, 5]);
}

#[test]
fn replacing_only_the_network_host_closes_third_party_claims() {
    compare_claim_exit(&separate_claim_host(), "DDD", "AAA", &[7, 8]);
}

#[test]
fn replacing_a_claim_source_protects_permanent_and_overlapping_rights() {
    let mut w = subject_world("AAA", SubjectKind::Vassal);
    paid_area(&mut w);
    let mut snapshot = w.capture_espionage();
    let mut other = snapshot.operations[0].clone();
    let CovertEffect::Claims { provinces, .. } = &mut other.effect else {
        unreachable!()
    };
    provinces.retain(|p| *p == 2);
    snapshot.serial += 1;
    other.id = snapshot.serial;
    other.actor = "DDD".into();
    snapshot.operations.push(other);
    w.restore_espionage(snapshot, day(1)).unwrap();
    let mut branch = decision(
        &w,
        vec![
            E::Scope(
                ScopeRef::CountryTag("CCC".into()),
                vec![E::AddPermanentClaim(ScopeRef::ProvinceId(4))],
            ),
            cede(1, "DDD"),
            E::ChangeTag("AAA".into()),
        ],
    );
    branch.execute(enact("DDD"), day(1)).unwrap();
    assert!(branch.was_tag("AAA", "DDD"));
    assert!(branch.diplomacy().has_claim("CCC", 2));
    assert!(branch.diplomacy().has_permanent_claim("CCC", 4));
    let after = branch.capture_espionage();
    assert_eq!(after.operations.len(), 1);
    assert_eq!(after.operations[0].actor, "AAA");
    branch.restore_espionage(after, day(1)).unwrap();
    assert_eq!(w.capture_espionage().operations.len(), 2);
}

fn agitation_pair() -> (World, World) {
    let mut active = subject_world("BBB", SubjectKind::Vassal);
    let mut control = active.clone();
    agitate(&mut active);
    month_start(&mut control, 2);
    for state in [&mut active, &mut control] {
        state
            .script_change(
                &crate::script::ScopeContext::country("CCC"),
                &E::AddLibertyDesire(7),
                day(2),
                None,
            )
            .unwrap();
    }
    assert_eq!(control.diplomacy().subject("CCC").unwrap().liberty_delta, 7);
    assert_eq!(active.diplomacy().subject("CCC").unwrap().liberty_delta, 8);
    (control, active)
}

#[test]
fn inherited_subject_keeps_only_the_unrelated_liberty_change() {
    let (mut control, mut active) = agitation_pair();
    let opening = active.clone();
    for state in [&mut control, &mut active] {
        state
            .absorb_country_provinces("DDD", "BBB", crate::AbsorptionCause::Inheritance, day(2))
            .unwrap();
        assert_eq!(state.diplomacy().subject("CCC").unwrap().overlord, "DDD");
        assert!(state.capture_espionage().operations.is_empty());
        check_restores(state, &opening, "DDD", day(2));
    }
    assert_eq!(
        active.diplomacy().subject("CCC"),
        control.diplomacy().subject("CCC")
    );
}

#[test]
fn a_transfer_back_before_commit_keeps_the_agitation_and_original_total() {
    let (_, mut active) = agitation_pair();
    let before = active.capture_espionage();
    active.transfer_subject_overlord("CCC", "DDD");
    active.transfer_subject_overlord("CCC", "BBB");
    active.reconcile_spy_targets(day(2));
    assert_eq!(active.capture_espionage().operations, before.operations);
    assert_eq!(active.diplomacy().subject("CCC").unwrap().liberty_delta, 8);
    assert!(active.diplomacy().transferred_subjects.is_empty());
}

#[test]
fn releasing_after_inheritance_does_not_charge_a_new_tie_or_a_failed_branch() {
    let (_, active) = agitation_pair();
    let subject = ScopeRef::CountryTag("CCC".into());
    let mut effects = vec![
        E::Inherit(ScopeRef::CountryTag("BBB".into())),
        E::Scope(subject.clone(), vec![E::GrantIndependence]),
        E::CreateVassal(subject.clone()),
        E::Scope(subject, vec![E::AddLibertyDesire(9)]),
    ];
    let mut live = decision(&active, effects.clone());
    let opening = live.clone();
    effects.push(E::InvalidGovernmentEffect("late".into()));
    let mut failed = decision(&active, effects);
    assert!(failed.execute(enact("DDD"), day(2)).is_err());
    assert_eq!(
        failed.capture_espionage().operations,
        active.capture_espionage().operations
    );
    assert_eq!(
        failed.diplomacy().subject("CCC"),
        active.diplomacy().subject("CCC")
    );
    live.execute(enact("DDD"), day(2)).unwrap();
    assert!(!live.is_playable_country("BBB"));
    assert!(live.capture_espionage().operations.is_empty());
    let tie = live.diplomacy().subject("CCC").unwrap();
    assert_eq!(tie.overlord, "DDD");
    assert_eq!(tie.liberty_delta, 9);
    check_restores(&live, &opening, "DDD", day(2));
}

#[path = "espionage_daily.rs"]
mod daily;
