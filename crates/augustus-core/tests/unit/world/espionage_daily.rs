// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::{
    SubjectUpgradeRules,
    script::{EventDef, ScopeKind, ScriptedDiplomaticAction},
};

const EVENT: &str = "delayed_inheritance";

fn schedule(w: &World, start: GameDate, effects: Vec<E>) -> World {
    let mut live = decision(
        w,
        vec![E::ScheduleEvent {
            kind: ScopeKind::Country,
            id: EVENT.into(),
            days: 1,
            random: 0,
        }],
    );
    let mut catalog = live.script_catalog().clone();
    catalog.events.insert(
        EVENT.into(),
        EventDef {
            id: EVENT.into(),
            kind: ScopeKind::Country,
            title_key: String::new(),
            desc_key: String::new(),
            picture_key: None,
            trigger: TriggerExpr::Always(true),
            mtth: None,
            is_triggered_only: true,
            fire_only_once: true,
            hidden: true,
            immediate: effects,
            options: vec![],
            after: vec![],
        },
    );
    live = live.with_script_catalog(catalog);
    live.execute(enact("DDD"), start).unwrap();
    let events = &live.script_state().scheduled_events;
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].event_id, EVENT);
    assert_eq!(events[0].target_country, "DDD");
    assert_eq!(events[0].fire_on, start.checked_add_days(1).unwrap());
    assert!(!live.script_state().fired_unique_events.contains(EVENT));
    live
}

fn inherit(tag: &str) -> E {
    E::Inherit(ScopeRef::CountryTag(tag.into()))
}

fn advance_scheduled(w: &World, start: GameDate, effects: Vec<E>) -> World {
    let opening = schedule(w, start, effects);
    let mut live = opening.clone();
    let mut sim = Simulation::new(start);
    sim.advance_days(&mut live, 1, None);
    assert_eq!(sim.clock().date(), start.checked_add_days(1).unwrap());
    assert!(live.script_state().scheduled_events.is_empty());
    assert!(live.script_state().fired_unique_events.contains(EVENT));
    check_restores(&live, &opening, "DDD", sim.clock().date());
    live
}

fn check_transfer(w: &World) {
    assert!(!w.is_playable_country("BBB"));
    assert_eq!(w.province(2).unwrap().owner.as_deref(), Some("DDD"));
    assert_eq!(w.diplomacy().subject("CCC").unwrap().overlord, "DDD");
    assert!(w.capture_espionage().operations.is_empty());
}

fn compare_scheduled_transfer(start: GameDate) {
    let (control, active) = agitation_pair();
    let control = advance_scheduled(&control, start, vec![inherit("BBB")]);
    let active = advance_scheduled(&active, start, vec![inherit("BBB")]);
    check_transfer(&control);
    check_transfer(&active);
    assert_eq!(control.diplomacy().subject("CCC").unwrap().liberty_delta, 7);
    assert_eq!(
        active.diplomacy().subject("CCC"),
        control.diplomacy().subject("CCC")
    );
}

#[test]
fn scheduled_inheritance_after_a_month_start() {
    compare_scheduled_transfer(day(2));
}

#[test]
fn scheduled_inheritance_on_the_next_month_start() {
    compare_scheduled_transfer(day(3).previous_day().unwrap());
}

#[test]
fn an_unrelated_order_after_the_event_cannot_change_the_settlement() {
    let (_, active) = agitation_pair();
    let date = day(2).checked_add_days(1).unwrap();
    let mut live = schedule(&active, day(2), vec![inherit("BBB")]);
    let _ = live.settle_scripts(date, &[], None, None);
    assert!(live.script_state().fired_unique_events.contains(EVENT));
    assert!(!live.is_playable_country("BBB"));
    let mut with_order = live.clone();
    with_order
        .execute(
            Command::SetArmyMaintenance {
                country: "DDD".into(),
                ratio_permille: 1000,
            },
            date,
        )
        .unwrap();
    for branch in [&mut live, &mut with_order] {
        branch.settle_rebels(date, false, None, None);
        branch.reconcile_spy_targets(date);
        check_transfer(branch);
    }
    assert_eq!(
        with_order.diplomacy().subject("CCC").unwrap().liberty_delta,
        7
    );
    assert_eq!(
        live.diplomacy().subject("CCC"),
        with_order.diplomacy().subject("CCC")
    );
    assert_eq!(
        serde_json::to_value(live.capture_espionage()).unwrap(),
        serde_json::to_value(with_order.capture_espionage()).unwrap()
    );
}

#[test]
fn scheduled_inheritance_preserves_another_source_of_the_same_claim() {
    let mut w = subject_world("AAA", SubjectKind::Vassal);
    paid_area(&mut w);
    let mut before = w.capture_espionage();
    let mut surviving = before.operations[0].clone();
    let CovertEffect::Claims { provinces, .. } = &mut surviving.effect else {
        unreachable!()
    };
    provinces.retain(|p| *p == 2);
    before.serial += 1;
    surviving.id = before.serial;
    surviving.actor = "DDD".into();
    before.operations.push(surviving.clone());
    w.restore_espionage(before, day(1)).unwrap();
    let mut after = advance_scheduled(&w, day(1), vec![inherit("AAA")]);
    assert!(!after.is_playable_country("AAA"));
    assert_eq!(after.diplomacy().subject("CCC").unwrap().overlord, "DDD");
    assert!(after.diplomacy().has_claim("CCC", 2));
    assert!(!after.diplomacy().has_claim("CCC", 4));
    let snapshot = after.capture_espionage();
    assert_eq!(snapshot.operations, vec![surviving]);
    after
        .restore_espionage(snapshot, day(1).checked_add_days(1).unwrap())
        .unwrap();
}

#[test]
fn monthly_annexation_uses_the_same_transfer_settlement() {
    let (mut control, mut active) = agitation_pair();
    let start = day(3).previous_day().unwrap();
    for w in [&mut control, &mut active] {
        let mut diplomacy = w.diplomacy().clone();
        diplomacy.add_subject("DDD", "BBB", SubjectKind::Vassal);
        let mut rules = w.diplomacy_rules().clone();
        rules.annex_min_opinion = -200;
        rules.annex_base_monthly_dip = 100;
        rules.diploannex_liberty_threshold = 101;
        *w = w
            .clone()
            .with_diplomacy(diplomacy)
            .with_diplomacy_rules(rules);
        w.country_mut("DDD").unwrap().monarch_power.dip = 200;
        w.execute(
            Command::StartAnnexation {
                actor: "DDD".into(),
                target: "BBB".into(),
            },
            start,
        )
        .unwrap();
        assert!(w.diplomacy().annexations().contains_key("BBB"));
        let opening = w.clone();
        let mut sim = Simulation::new(start);
        sim.advance_days(w, 1, None);
        assert_eq!(sim.clock().date(), day(3));
        assert!(!w.diplomacy().annexations().contains_key("BBB"));
        check_transfer(w);
        check_restores(w, &opening, "DDD", day(3));
    }
    assert_eq!(
        active.diplomacy().subject("CCC"),
        control.diplomacy().subject("CCC")
    );
}

const UPGRADE: &str = "claims";

fn upgrade_world(on_remove: bool) -> World {
    let mut w = subject_world("AAA", SubjectKind::Vassal);
    paid_area(&mut w);
    let mut rules = w.diplomacy_rules().clone();
    let mut upgrade = SubjectUpgradeRules::default();
    let effect = E::RemoveClaim(ScopeRef::ProvinceId(2));
    if on_remove {
        upgrade.removed_effect.push(effect);
    } else {
        upgrade.effect.push(effect);
    }
    rules.subject_upgrades.insert(UPGRADE.into(), upgrade);
    w.with_diplomacy_rules(rules)
}

fn upgrade_order(revoke: bool) -> Command {
    Command::UpgradeSubject {
        actor: "AAA".into(),
        subject: "CCC".into(),
        id: UPGRADE.into(),
        revoke,
    }
}

fn compare_removed_claim(content: &World, direct: &World, wrapped: &World) {
    for live in [wrapped, direct] {
        assert!(!live.diplomacy().has_claim("CCC", 2));
        assert!(live.diplomacy().has_claim("CCC", 4));
        check_restores(live, content, "AAA", day(1));
    }
    assert_eq!(
        direct.capture_espionage().operations,
        wrapped.capture_espionage().operations
    );
}

#[test]
fn applying_an_upgrade_directly_commits_its_claim_effect() {
    let opening = upgrade_world(false);
    check_restores(&opening, &opening, "AAA", day(1));
    let mut wrapped = opening.clone();
    wrapped.execute(upgrade_order(false), day(1)).unwrap();
    let mut direct = opening.clone();
    direct
        .apply_subject_upgrade("AAA", "CCC", UPGRADE, day(1), None, None)
        .unwrap();
    assert!(
        direct
            .diplomacy()
            .subject("CCC")
            .unwrap()
            .upgrades
            .contains(UPGRADE)
    );
    compare_removed_claim(&opening, &direct, &wrapped);
}

fn compare_upgrade_removal(clear: bool) {
    let mut opening = upgrade_world(true);
    opening.execute(upgrade_order(false), day(1)).unwrap();
    check_restores(&opening, &opening, "AAA", day(1));
    let mut wrapped = opening.clone();
    wrapped.execute(upgrade_order(true), day(1)).unwrap();
    let mut direct = opening.clone();
    if clear {
        direct.clear_subject_upgrades("CCC", day(1), None).unwrap();
    } else {
        direct
            .revoke_subject_upgrade("AAA", "CCC", UPGRADE, day(1), None, None)
            .unwrap();
    }
    assert!(
        direct
            .diplomacy()
            .subject("CCC")
            .unwrap()
            .upgrades
            .is_empty()
    );
    compare_removed_claim(&opening, &direct, &wrapped);
}

#[test]
fn revoking_an_upgrade_directly_commits_its_claim_effect() {
    compare_upgrade_removal(false);
}

#[test]
fn clearing_upgrades_directly_commits_their_claim_effects() {
    compare_upgrade_removal(true);
}

#[test]
fn nested_upgrade_removal_waits_for_the_decision_to_finish() {
    let mut w = upgrade_world(true);
    w.execute(upgrade_order(false), day(1)).unwrap();
    let previous = w.capture_espionage().operations;
    let mut failed = decision(
        &w,
        vec![
            E::GrantIndependence,
            E::InvalidGovernmentEffect("late".into()),
        ],
    );
    assert!(failed.execute(enact("CCC"), day(1)).is_err());
    assert!(
        failed
            .diplomacy()
            .subject("CCC")
            .unwrap()
            .upgrades
            .contains(UPGRADE)
    );
    assert!(failed.diplomacy().has_claim("CCC", 2));
    assert_eq!(failed.capture_espionage().operations, previous);
    let opening = decision(
        &w,
        vec![E::GrantIndependence, E::AddClaim(ScopeRef::ProvinceId(2))],
    );
    let mut live = opening.clone();
    live.execute(enact("CCC"), day(1)).unwrap();
    assert!(live.diplomacy().subject("CCC").is_none());
    assert!(live.diplomacy().has_claim("CCC", 2));
    assert_eq!(live.capture_espionage().operations, previous);
    check_restores(&live, &opening, "AAA", day(1));
}

#[test]
fn resolving_a_diplomatic_action_directly_commits_its_claim_effect() {
    let mut w = subject_world("AAA", SubjectKind::Vassal);
    paid_area(&mut w);
    let mut catalog = w.script_catalog().clone();
    catalog.scripted_diplomatic_actions.insert(
        "renounce".into(),
        ScriptedDiplomaticAction {
            category: "exchange".into(),
            require_acceptance: false,
            is_visible: TriggerExpr::Always(true),
            is_allowed: TriggerExpr::Always(true),
            on_accept: vec![E::RemoveClaim(ScopeRef::ProvinceId(2))],
            on_decline: vec![],
            ai_will_do: TriggerExpr::Always(false),
            ai_acceptance: vec![],
        },
    );
    let opening = w.with_script_catalog(catalog);
    let mut direct = opening.clone();
    assert!(
        direct
            .quote_scripted_action("CCC", "BBB", "renounce", day(1), None)
            .allowed
    );
    assert!(direct.diplomacy().has_claim("CCC", 2));
    direct
        .resolve_scripted_action("CCC", "BBB", "renounce", true, day(1), None, None)
        .unwrap();
    let mut wrapped = opening.clone();
    wrapped
        .execute(
            Command::SendScriptedAction {
                actor: "CCC".into(),
                target: "BBB".into(),
                id: "renounce".into(),
            },
            day(1),
        )
        .unwrap();
    compare_removed_claim(&opening, &direct, &wrapped);
}

#[test]
fn monthly_review_keeps_valid_agitation_growth_after_temporary_land_loss() {
    let (_, active) = agitation_pair();
    let start = day(3).previous_day().unwrap();
    let mut ordinary = active.clone();
    Simulation::new(start).advance_days(&mut ordinary, 1, None);
    let restored = advance_scheduled(&active, start, vec![cede(1, "DDD"), cede(1, "AAA")]);
    assert_eq!(restored.province(1).unwrap().owner.as_deref(), Some("AAA"));
    assert_eq!(
        ordinary.diplomacy().subject("CCC").unwrap().liberty_delta,
        9
    );
    assert_eq!(
        restored.diplomacy().subject("CCC"),
        ordinary.diplomacy().subject("CCC")
    );
    let before = ordinary.capture_espionage();
    let after = restored.capture_espionage();
    assert_eq!(after.operations, before.operations);
    assert_eq!(
        serde_json::to_value(after.streams).unwrap(),
        serde_json::to_value(before.streams).unwrap()
    );
}
