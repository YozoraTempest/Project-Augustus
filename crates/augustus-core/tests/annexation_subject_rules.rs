// SPDX-License-Identifier: GPL-3.0-only

#[path = "common/military.rs"]
mod common;

use std::collections::BTreeMap;

use augustus_core::{
    Command, CommandError, Country, DiplomaticAction, DiplomacyError, DiplomacyRules,
    DiplomacyState, EventKind, EventSink, Faith, GameDate, Province, ProvinceKind, REBEL_TAG,
    ReligionRules, Simulation, SubjectKind, SubjectTypeRules, SubjectUpgradeRules, TradeGraph,
    TradeNode, World,
    script::{EffectStmt, ScopeRef},
};

#[test]
fn integration_checks_faith_group_and_cleans_up_the_annexed_subject() {
    let date = GameDate::new(1500, 1, 1).unwrap();
    let mut provinces = BTreeMap::new();
    let countries = [(1, "AAA", "a"), (2, "BBB", "b"), (3, "CCC", "a")].map(
        |(id, tag, faith)| {
            let mut province = Province::new(ProvinceKind::Land);
            province.owner = Some(tag.into());
            province.controller = Some(tag.into());
            province.development.tax = Some(1);
            province.development.production = Some(1);
            province.development.manpower = Some(1);
            provinces.insert(id, province);
            let mut country = Country::new(tag);
            country.capital = Some(id);
            country.religion = Some(faith.into());
            country.monarch_power.dip = 60;
            country
        },
    );
    let subject_type = SubjectTypeRules {
        type_id: "custom_union".into(),
        kind: SubjectKind::PersonalUnion,
        can_be_integrated: true,
        integration_requires_same_religion_group: Some(true),
        relative_power_class: 0,
        ..SubjectTypeRules::default()
    };
    let mut diplomacy: DiplomacyState = serde_json::from_value(serde_json::json!({
        "last_tributary_offer": 0,
        "favors_milli": [[["BBB", "CCC"], 500], [["AAA", "BBB"], 1000], [["CCC", "AAA"], 750]],
        "scripted_trust_milli": [[["BBB", "AAA"], 5], [["CCC", "BBB"], -10], [["AAA", "CCC"], -20]],
        "rivals": [[["BBB", "CCC"], date], [["CCC", "BBB"], date], [["CCC", "AAA"], date]],
        "rival_bans": [[["AAA", "BBB"], date], [["BBB", "AAA"], date]]
    }))
    .unwrap();
    diplomacy.add_subject_type_since("AAA", "BBB", &subject_type, None);
    diplomacy.add_royal_marriage("BBB", "CCC");
    diplomacy.add_guarantee("AAA", "BBB");
    diplomacy.add_guarantee("BBB", "CCC");
    diplomacy.add_guarantee("CCC", "AAA");
    let market = TradeNode {
        members: [1, 2, 3].into(),
        ..TradeNode::default()
    };
    let mut world = World::new(
        countries.into_iter().chain([Country::new(REBEL_TAG)]),
        provinces,
        [1, 2, 3],
        [],
        common::military_rules(),
        [],
    )
    .unwrap()
    .with_diplomacy(diplomacy)
    .with_diplomacy_rules(DiplomacyRules {
        annex_min_opinion: 0,
        annex_base_monthly_dip: 24,
        subject_types: [(subject_type.type_id.clone(), subject_type)].into(),
        subject_upgrades: [(
            "charter".into(),
            SubjectUpgradeRules {
                removed_effect: vec![EffectStmt::Scope(
                    ScopeRef::Overlord,
                    vec![EffectStmt::SetCountryFlag("charter_ended".into())],
                )],
                ..SubjectUpgradeRules::default()
            },
        )]
        .into(),
        ..DiplomacyRules::default()
    })
    .with_trade_graph(TradeGraph::new([("market".into(), market)].into()).unwrap());
    let faith = |group: &str| Faith {
        group: group.into(),
        ..Faith::default()
    };
    let religions = |group_b| ReligionRules {
        faiths: [("a".into(), faith("one")), ("b".into(), faith(group_b))].into(),
        ..ReligionRules::default()
    };
    world = world.with_religion_rules(religions("two"));
    let annex = || Command::StartAnnexation {
        actor: "AAA".into(),
        target: "BBB".into(),
    };
    assert_eq!(
        world
            .quote_diplomatic_action("AAA", "BBB", DiplomaticAction::StartAnnexation, date)
            .error_code,
        Some("diplomacy.subject_not_annexable"),
    );
    assert!(matches!(
        world.execute(annex(), date),
        Err(CommandError::Diplomacy(DiplomacyError::SubjectNotAnnexable))
    ));

    world = world.with_religion_rules(religions("one"));
    world
        .apply_subject_upgrade("AAA", "BBB", "charter", date, None, None)
        .unwrap();
    world.execute(annex(), date).unwrap();
    world = world.with_religion_rules(religions("two"));
    let mut simulation = Simulation::new(date);
    simulation.advance_days(&mut world, 31, None);
    let progress = &world.diplomacy().annexations()["BBB"];
    assert!(progress.paused);
    assert_eq!(progress.progress_dip_milli, 0);
    assert_eq!(world.diplomacy().favors_owed_milli("BBB", "CCC"), 500);
    assert_eq!(world.diplomacy().scripted_trust_delta_milli("CCC", "BBB"), -10);

    world = world.with_religion_rules(religions("one"));
    let mut events = EventSink::for_commit();
    simulation.advance_days_with_events(&mut world, 31, None, Some(&mut events));
    assert_eq!(world.province(2).unwrap().owner.as_deref(), Some("AAA"));
    assert!(world.script_state().country_flags["AAA"].contains("charter_ended"));
    let diplomacy = world.diplomacy();
    assert!(diplomacy.subject("BBB").is_none());
    assert!(!diplomacy.married("BBB", "CCC"));
    assert!(!diplomacy.guarantees("AAA", "BBB"));
    assert!(!diplomacy.guarantees("BBB", "CCC"));
    assert!(diplomacy.guarantees("CCC", "AAA"));
    assert!(!diplomacy.rival("BBB", "CCC"));
    assert!(!diplomacy.rival("CCC", "BBB"));
    assert!(diplomacy.rival("CCC", "AAA"));
    assert_eq!(diplomacy.rival_banned_until("AAA", "BBB"), None);
    assert_eq!(diplomacy.rival_banned_until("BBB", "AAA"), None);
    assert_eq!(diplomacy.favors_owed_milli("BBB", "CCC"), 0);
    assert_eq!(diplomacy.favors_owed_milli("AAA", "BBB"), 0);
    assert_eq!(diplomacy.favors_owed_milli("CCC", "AAA"), 750);
    assert_eq!(diplomacy.scripted_trust_delta_milli("BBB", "AAA"), 0);
    assert_eq!(diplomacy.scripted_trust_delta_milli("CCC", "BBB"), 0);
    assert_eq!(diplomacy.scripted_trust_delta_milli("AAA", "CCC"), -20);
    assert!(events.drain().any(|event| matches!(
        event.kind,
        EventKind::AnnexationCompleted { ref overlord, ref subject, provinces: 1 }
            if overlord == "AAA" && subject == "BBB"
    )));
}
