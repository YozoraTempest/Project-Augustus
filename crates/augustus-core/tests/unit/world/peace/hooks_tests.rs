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
