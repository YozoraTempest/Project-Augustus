// SPDX-License-Identifier: GPL-3.0-only
use super::*;
use crate::{
    CasusBelli, Country, Development, GameDate, IdeaGroupProgress, IdeaRules, MissionCatalog,
    MissionDef, MissionSeriesDef, MissionStatus, NationalIdeaRules, Province, ProvinceKind,
    SubjectKind, TimedTask, War, mercenaries,
    politics::CoreGrade,
    rivalry,
    script::{ScopeTarget, TriggerExpr},
    world::trade::test_fixtures::military_rules,
};
fn date() -> GameDate {
    GameDate::new(1500, 1, 1).unwrap()
}
fn world() -> World {
    let countries = ["AAA", "BBB", "CCC", "DDD", "YYY", "ZZZ"].map(Country::new);
    let land = ["AAA", "BBB", "CCC", "AAA", "DDD"]
        .into_iter()
        .enumerate()
        .map(|(i, t)| {
            let mut p = Province::new(ProvinceKind::Land);
            p.owner = Some(t.into());
            p.controller = p.owner.clone();
            p.development = Development {
                tax: Some(1),
                production: Some(2),
                manpower: Some(3),
            };
            p.set_core_grade(t, Some(CoreGrade::Full));
            if i == 0 {
                p.controller = Some("CCC".into());
                p.set_core_grade("BBB", Some(CoreGrade::Full));
            }
            if i == 1 {
                p.set_core_grade("ZZZ", Some(CoreGrade::Territorial));
            }
            (i as u32 + 1, p)
        })
        .collect();
    let mut w = World::new(countries, land, 1..=5, [], military_rules(), []).unwrap();
    w.take_change_log();
    w
}
#[test]
fn complex_world_moves_live_references_once() {
    let mut w = world();
    let old = w.country_instance("AAA");
    let enemy = w.country_instance("CCC");
    w.rivalry
        .accounts
        .entry(enemy)
        .or_default()
        .slots
        .push(rivalry::RivalSlot {
            target: old.clone(),
            selected_on: date(),
        });
    w.diplomacy.add_alliance("AAA", "BBB");
    w.diplomacy.add_historical_marriage("AAA", "BBB", date());
    w.diplomacy.grant_military_access("BBB", "AAA");
    w.diplomacy.add_subject("AAA", "DDD", SubjectKind::Vassal);
    w.diplomacy.add_claim("AAA", 3);
    w.war_state
        .insert(War::new(1, "AAA", "CCC", date(), CasusBelli::NoCb));
    w.hre.emperor = Some("AAA".into());
    w.hre.electors.insert("BBB".into());
    w.hre.elector_votes.insert("BBB".into(), "AAA".into());
    w.country_mut("AAA")
        .unwrap()
        .merchants
        .insert("AAA".into(), crate::MerchantAssignment::Collect);
    w.script_state
        .global_event_targets
        .insert("AAA".into(), ScopeTarget::Country("AAA".into()));
    w.script_state.country_flags.row("AAA").insert("AAA".into());
    w.override_country_name("AAA", "dynasty").unwrap();
    w.change_country_color("AAA", [1, 2, 3]).unwrap();
    w.diplomacy.add_alliance("ZZZ", "CCC");
    w.war_state
        .truces
        .push(crate::Truce::new(["CCC".into(), "ZZZ".into()], date()));
    w.country_mut("ZZZ").unwrap().finances.refund(123.into());
    let event = w.change_tag_atomic("AAA", "ZZZ", date()).unwrap();
    assert_eq!(event.old_instance, old);
    assert_eq!(
        w.take_identity_events(),
        [WorldEvent::IdentityChanged(event)]
    );
    assert!(w.take_identity_events().is_empty());
    assert_eq!(w.country("ZZZ").unwrap().tag(), "ZZZ");
    assert_ne!(
        w.country("ZZZ").unwrap().finances.treasury(),
        crate::Money::from(123)
    );
    assert!(w.country("ZZZ").unwrap().merchants.contains_key("AAA"));
    assert!(w.diplomacy.allied("BBB", "ZZZ"));
    assert!(!w.diplomacy.allied("CCC", "ZZZ"));
    assert!(w.war_state.truces.is_empty());
    assert!(w.diplomacy.has_military_access("BBB", "ZZZ"));
    assert!(!w.diplomacy.has_military_access("ZZZ", "BBB"));
    assert!(w.diplomacy.married("BBB", "ZZZ"));
    assert_eq!(w.diplomacy.subjects["DDD"].overlord, "ZZZ");
    assert!(w.diplomacy.has_claim("ZZZ", 3));
    assert!(w.is_rival("CCC", "ZZZ"));
    assert_eq!(w.war_between("ZZZ", "CCC").unwrap().attacker(), "ZZZ");
    assert!(!w.at_war("AAA", "CCC"));
    assert_eq!(w.hre.emperor.as_deref(), Some("ZZZ"));
    assert_eq!(w.hre.elector_votes["BBB"], "ZZZ");
    assert_eq!(
        w.script_state.global_event_targets["AAA"],
        ScopeTarget::Country("ZZZ".into())
    );
    assert!(w.script_state.country_flags["ZZZ"].contains("AAA"));
    assert_eq!(w.country_identity("ZZZ").unwrap().color, Some([1, 2, 3]));
    let change = w.take_change_log();
    assert_eq!(change.map_control_provinces, [1, 4].into());
    assert!(
        change
            .domains
            .contains(DirtyDomains::IDENTITY | DirtyDomains::DIPLOMACY | DirtyDomains::TRADE)
    );
}
#[test]
fn contracts_and_reserves_follow_employer() {
    let mut w = world();
    let employer = w.country_instance("AAA");
    let quote = mercenaries::Quote {
        employer: employer.clone(),
        template_id: "AAA".into(),
        province: 1,
        task: TimedTask {
            started_on: date(),
            completes_on: GameDate::new(1500, 1, 15).unwrap(),
        },
        units: [1, 0, 0],
        capacity: 1000,
        monthly: 1.into(),
        cost: 1.into(),
        leader: false,
        counts: true,
    };
    w.military.mercenaries.contracts.insert(
        1,
        mercenaries::Contract {
            quote,
            contract_seq: 1,
            arrived: false,
            general: None,
        },
    );
    w.military.mercenaries.pools.push(mercenaries::Pool {
        employer,
        template_id: "AAA".into(),
        balance: 500.into(),
        capacity: 1000,
    });
    let e = w.change_tag_atomic("AAA", "ZZZ", date()).unwrap();
    let f = w.capture_mercenaries();
    assert_eq!(f.contracts[&1].quote.employer, e.new_instance);
    assert_eq!(f.pools[0].employer, e.new_instance);
    assert_eq!(f.pools[0].template_id, "AAA");
}
#[test]
fn preserves_grade_and_foreign_occupation() {
    let mut w = world();
    w.change_tag_atomic("AAA", "ZZZ", date()).unwrap();
    let p = w.province(1).unwrap();
    assert_eq!(p.controller.as_deref(), Some("CCC"));
    assert_eq!(p.core_grade("ZZZ"), Some(CoreGrade::Full));
    assert_eq!(p.core_grade("BBB"), Some(CoreGrade::Full));
    assert!(!p.cores.contains("AAA"));
    assert_eq!(
        w.province(2).unwrap().core_grade("ZZZ"),
        Some(CoreGrade::Territorial)
    );
}
#[test]
fn rejects_occupied_unknown_and_cyclic_without_writes() {
    let mut w = world();
    for (t, e) in [
        ("BBB", IdentityError::Occupied),
        ("AAA", IdentityError::Cycle),
        ("QQQ", IdentityError::Unknown),
    ] {
        assert_eq!(w.change_tag_atomic("AAA", t, date()), Err(e));
        assert!(w.capture_identity_lineage().history.is_empty());
        assert!(w.take_change_log().domains.is_empty());
        assert!(w.take_identity_events().is_empty());
    }
    w.change_tag_atomic("AAA", "YYY", date()).unwrap();
    w.change_tag_atomic("YYY", "ZZZ", date()).unwrap();
    let before = w.capture_identity_lineage();
    assert_eq!(
        w.change_tag_atomic("ZZZ", "AAA", date()),
        Err(IdentityError::Cycle)
    );
    assert_eq!(before, w.capture_identity_lineage());
    assert!(w.was_tag("ZZZ", "AAA"));
}
#[test]
fn restored_country_does_not_inherit_ancestors() {
    let mut w = world();
    w.change_tag_atomic("AAA", "YYY", date()).unwrap();
    let e = w.change_tag_atomic("YYY", "ZZZ", date()).unwrap();
    let p = w.provinces.get_mut(&4).unwrap();
    p.owner = Some("YYY".into());
    p.controller = p.owner.clone();
    w.reindex_owned_land();
    assert_ne!(w.country_instance("YYY"), e.old_instance);
    let snap = w.capture_identity_lineage();
    w.restore_identity_lineage(snap).unwrap();
    assert!(!w.was_tag("YYY", "AAA"));
    assert!(w.was_tag("ZZZ", "AAA"));
    assert!(w.was_tag("ZZZ", "YYY"));
}
#[test]
fn tasks_and_ideas_keep_progress() {
    let mut catalog = MissionCatalog::default();
    for (id, slot, potential) in [
        ("generic", 1, TriggerExpr::Always(true)),
        ("new", 2, TriggerExpr::Tag("ZZZ".into())),
        ("old", 2, TriggerExpr::Tag("AAA".into())),
    ] {
        catalog.series.push(MissionSeriesDef {
            id: id.into(),
            slot,
            generic: slot == 1,
            ai: true,
            has_country_shield: true,
            potential,
            mission_ids: vec![id.into()],
        });
        catalog.missions.insert(
            id.into(),
            MissionDef {
                id: id.into(),
                series_id: id.into(),
                slot,
                position: 1,
                art_key: String::new(),
                required_missions: if id == "new" {
                    vec!["old".into()]
                } else {
                    vec![]
                },
                provinces_to_highlight: None,
                trigger: TriggerExpr::Always(true),
                effect: vec![crate::script::EffectStmt::AddStability(1)],
            },
        );
    }
    let mut rules = IdeaRules::default();
    for t in ["AAA", "ZZZ"] {
        rules.national.insert(
            t.into(),
            NationalIdeaRules {
                id: format!("{t}_ideas"),
                ..Default::default()
            },
        );
    }
    let mut w = world().with_idea_rules(rules).with_mission_catalog(catalog);
    let complete = |tag: &str, id: &str| crate::Command::CompleteMission {
        country: tag.into(),
        mission_id: id.into(),
    };
    w.execute(complete("AAA", "generic"), date()).unwrap();
    w.execute(complete("AAA", "old"), date()).unwrap();
    assert_eq!(w.country("AAA").unwrap().stability, 2);
    let progress = IdeaGroupProgress {
        group: "trade".into(),
        purchased: 4,
        paid: vec![400, 380, 360, 340],
    };
    w.country_mut("AAA")
        .unwrap()
        .idea_groups
        .push(progress.clone());
    w.change_tag_atomic("AAA", "ZZZ", date()).unwrap();
    assert_eq!(w.effective_national_ideas("ZZZ").unwrap().id, "AAA_ideas");
    w.swap_non_generic_missions("ZZZ");
    w.swap_non_generic_missions("ZZZ");
    let tree = w.country_mission_tree("ZZZ", date());
    assert_eq!(tree.len(), 2);
    assert!(
        tree.iter()
            .any(|n| n.mission_id == "generic" && n.status == MissionStatus::Completed)
    );
    assert!(
        tree.iter()
            .any(|n| n.mission_id == "new" && n.status == MissionStatus::Available)
    );
    assert!(w.execute(complete("ZZZ", "generic"), date()).is_err());
    assert_eq!(w.country("ZZZ").unwrap().stability, 2);
    w.swap_free_idea_group("ZZZ");
    assert_eq!(w.effective_national_ideas("ZZZ").unwrap().id, "ZZZ_ideas");
    assert_eq!(w.country("ZZZ").unwrap().idea_groups(), [progress]);
}

#[test]
fn colonial_and_presentation_state_round_trip() {
    let mut w = world();
    w.diplomacy.add_subject("BBB", "AAA", SubjectKind::Colony);
    let c = w.country_mut("AAA").unwrap();
    c.capital = Some(1);
    c.government = Some(crate::GovernmentPublic {
        kind: "monarchy".into(),
        base_rank: 1,
        slots: vec![],
        legacy: None,
    });
    w.rename_capital("AAA", "city").unwrap();
    w.change_province_name(1, "province").unwrap();
    w.override_country_name("AAA", "realm").unwrap();
    w.change_tag_atomic("AAA", "ZZZ", date()).unwrap();
    assert!(w.is_former_colonial_nation("ZZZ"));
    assert!(!w.is_former_colonial_nation("AAA"));
    w.set_government_rank("ZZZ", 3).unwrap();
    assert_eq!(w.set_government_rank("ZZZ", 4), Err(IdentityError::Rank));
    assert_eq!(
        w.country("ZZZ")
            .unwrap()
            .government
            .as_ref()
            .unwrap()
            .base_rank,
        3
    );
    let bytes = serde_json::to_vec(&w.capture_identity_lineage()).unwrap();
    w.restore_country_name("ZZZ").unwrap();
    w.restore_identity_lineage(serde_json::from_slice(&bytes).unwrap())
        .unwrap();
    assert_eq!(
        w.country_identity("ZZZ").unwrap().name.as_deref(),
        Some("realm")
    );
    assert_eq!(w.province_name_override(1), Some("province"));
    assert_eq!(w.province(1).unwrap().city_name.as_deref(), Some("city"));
}

#[test]
fn landless_belligerent_cannot_be_taken_over() {
    let mut w = world();
    w.war_state
        .insert(War::new(1, "ZZZ", "CCC", date(), CasusBelli::NoCb));
    assert_eq!(
        w.change_tag_atomic("AAA", "ZZZ", date()),
        Err(IdentityError::Occupied)
    );
    assert!(w.at_war("ZZZ", "CCC"));
    assert!(!w.at_war("AAA", "CCC"));
    assert!(w.take_identity_events().is_empty());
}
