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
fn directed_bonuses_keep_order_and_discard_the_replaced_identity() {
    let mut w = world();
    let mut before = BTreeMap::new();
    let mut after = BTreeMap::new();
    let tags = ["ZZZ", "DDD", "CCC", "BBB", "AAA"];
    let renamed = |tag: &str| if tag == "AAA" { "ZZZ" } else { tag }.to_owned();
    for actor in tags {
        for target in tags {
            if actor == target {
                continue;
            }
            let value = before.len() as i32 + 1;
            w.set_improve_relation_bonus(actor, target, value);
            before.insert((actor.to_owned(), target.to_owned()), value);
            if actor != "ZZZ" && target != "ZZZ" {
                after.insert((renamed(actor), renamed(target)), value);
            }
        }
    }
    let original = w.clone();
    for target in tags {
        w.set_improve_relation_bonus("BBB", target, 0);
    }
    assert!(w.improve_relation_bonuses.keys().all(|(a, _)| a != "BBB"));
    assert!(original.improve_relation_bonuses.iter().eq(before.iter()));
    for ((actor, target), &value) in &before {
        if actor == "BBB" {
            w.set_improve_relation_bonus(actor, target, value);
        }
    }
    assert_eq!(
        w.change_tag_atomic("AAA", "CCC", date()),
        Err(IdentityError::Occupied)
    );
    assert!(w.improve_relation_bonuses.iter().eq(before.iter()));
    w.change_tag_atomic("AAA", "ZZZ", date()).unwrap();
    assert!(w.improve_relation_bonuses.iter().eq(after.iter()));
    assert!(original.improve_relation_bonuses.iter().eq(before.iter()));
}

#[test]
fn complex_world_moves_live_references_once() {
    let mut w = world();
    let old = w.country_instance("AAA");
    let enemy = w.country_instance("CCC");
    w.assign_rival("CCC", "AAA", date());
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
    let key = crate::ModifierKey::HeirChance;
    w.diplomacy_rules
        .marriage_modifiers
        .insert(key, crate::ModifierValue::Permille(50));
    w.diplomacy.add_historical_marriage("AAA", "BBB", date());
    assert_eq!(w.country_rate("AAA", key), 50);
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
    assert_eq!(w.country_rate("ZZZ", key), 50);
    assert_eq!(w.country_rate("BBB", key), 50);
    assert_eq!(w.country_rate("AAA", key), 0);
    assert_eq!(w.diplomacy.subjects["DDD"].overlord, "ZZZ");
    assert!(w.diplomacy.has_claim("ZZZ", 3));
    assert!(w.is_rival("CCC", "ZZZ"));
    assert!(
        w.rivalry.accounts[&w.country_instance("CCC")]
            .slots
            .iter()
            .all(|slot| slot.target == w.country_instance("ZZZ"))
    );
    assert_eq!(w.war_between("ZZZ", "CCC").unwrap().attacker(), "ZZZ");
    assert!(!w.at_war("AAA", "CCC"));
    assert_eq!(w.hre.emperor.as_deref(), Some("ZZZ"));
    assert_eq!(w.hre.elector_votes["BBB"], "ZZZ");
    assert_eq!(
        w.script_state.global_event_targets["AAA"],
        ScopeTarget::Country("ZZZ".into())
    );
    assert!(w.script_state.country_flags["ZZZ"].contains("AAA"));
    assert_eq!(w.country("ZZZ").unwrap().override_color, Some([1, 2, 3]));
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
    w.change_province_name(1, "temporary").unwrap();
    w.restore_identity_lineage(serde_json::from_slice(&bytes).unwrap())
        .unwrap();
    assert_eq!(
        w.country("ZZZ").unwrap().override_name.as_deref(),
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

#[test]
fn g10_known_endpoints_and_private_revisions() {
    use crate::sync::{SeatFrame, SeatSyncTarget};
    let mut w = world();
    let frame = || SeatFrame {
        date: date(),
        humans: &["AAA", "BBB"],
        events: &[],
    };
    let full = [0, 2, 2, 2, 2, 2];
    let (baseline, mut observer) = w.extract_seat_baseline(
        SeatSyncTarget::Observer {
            focus: Some("AAA".into()),
        },
        &full,
        frame(),
    );
    let e = baseline.initial.extensions().unwrap();
    assert!(e.idea_version.is_empty() && e.formation_version.is_empty());
    assert_eq!(e.identity_generations["AAA"], Some(1));
    let (player, mut other) =
        w.extract_seat_baseline(SeatSyncTarget::Country("BBB".into()), &full, frame());
    let e = player.initial.extensions().unwrap();
    assert_eq!(e.idea_version.keys().collect::<Vec<_>>(), ["BBB"]);
    assert_eq!(e.formation_version.keys().collect::<Vec<_>>(), ["BBB"]);
    let (_, mut hidden) = w.extract_seat_baseline(
        SeatSyncTarget::Country("BBB".into()),
        &[0, 0, 2, 0, 0, 0],
        frame(),
    );
    let edge = w.change_tag_atomic("AAA", "ZZZ", date()).unwrap();
    let changes = w.take_change_log();
    let visible = w.extract_seat_delta(&mut observer, frame(), &changes, None);
    let e = visible.extensions().unwrap();
    assert_eq!(e.identity_generations["AAA"], None);
    assert_eq!(
        e.identity_links["AAA"],
        Some(("ZZZ".into(), edge.new_instance.generation))
    );
    assert!(e.idea_version.is_empty() && e.formation_version.is_empty());
    let one = w.extract_seat_delta(&mut other, frame(), &changes, None);
    assert!(one.forgotten.contains("AAA"));
    let e = one.extensions().unwrap();
    assert!(e.identity_links.is_empty());
    assert_eq!(e.identity_generations["AAA"], None);
    assert_eq!(
        e.identity_generations["ZZZ"],
        Some(edge.new_instance.generation)
    );
    let none = w.extract_seat_delta(&mut hidden, frame(), &changes, None);
    assert!(
        none.extensions()
            .is_none_or(|e| e.identity_links.is_empty() && e.identity_generations.is_empty())
    );
    let mut forged = baseline;
    forged
        .initial
        .extensions_mut()
        .idea_version
        .insert("AAA".into(), Some(1));
    assert!(
        world()
            .apply_authoritative_baseline(&world(), &forged)
            .is_err()
    );
}

#[test]
fn formation_seat_rejects_queued_old_actor_even_after_revival() {
    use crate::{
        Command, CommandError, Simulation,
        lockstep::{Host, Proposal},
        script::{DecisionDef, EffectStmt, ScriptCatalog},
    };
    let mut catalog = ScriptCatalog::default();
    catalog.decisions.insert(
        "form".into(),
        DecisionDef {
            id: "form".into(),
            title_key: String::new(),
            desc_key: String::new(),
            major: false,
            potential: TriggerExpr::Always(true),
            allow: TriggerExpr::Always(true),
            effect: vec![EffectStmt::ChangeTag("ZZZ".into())],
            ai_will_do: Default::default(),
        },
    );
    let mut w = world().with_script_catalog(catalog);
    let mut host = Host::local(&mut w, 1, Some("AAA")).unwrap();
    let request = |sequence| Proposal {
        seat: 1,
        generation: 1,
        sequence,
        command: Command::EnactDecision {
            country: "AAA".into(),
            decision_id: "form".into(),
        },
    };
    host.submit(1, request(1)).unwrap();
    host.submit(1, request(2)).unwrap();
    let (_, out) = host
        .seal_local(&mut w, &mut Simulation::new(date()), vec![], false, None)
        .unwrap();
    assert!(out.receipts[0].result.is_ok(), "{out:?}");
    assert_eq!(out.receipts[1].result, Err(CommandError::IdentityChanged));
    assert_eq!(host.seats()[&1].country, "ZZZ");
    assert_eq!(host.seat_for_peer(1), Some(1));
    let p = w.provinces.get_mut(&4).unwrap();
    p.owner = Some("AAA".into());
    p.controller = p.owner.clone();
    w.reindex_owned_land();
    assert!(host.submit(1, request(3)).is_err());
}

#[test]
fn v25_formation_restores_generations_before_lineage() {
    let opening = world();
    let mut w = opening.clone();
    let edge = w.change_tag_atomic("AAA", "ZZZ", date()).unwrap();
    w.override_country_name("ZZZ", "united").unwrap();
    w.change_province_name(1, "new name").unwrap();
    let save = crate::SaveEnvelope {
        schema_version: crate::SAVE_SCHEMA_VERSION,
        module_id: "eu4".into(),
        content_root: "mini".into(),
        rules_selection: w.rules_selection().clone(),
        opening_date: date(),
        debug_tainted: false,
        game: crate::SavedGame::capture(&w, &crate::Simulation::new(date()), "ZZZ"),
    };
    let bytes = crate::SaveCodec::encode_json(&save).unwrap();
    let restored = crate::SaveCodec::decode_json(&bytes)
        .unwrap()
        .game
        .restore(&opening)
        .unwrap()
        .world;
    assert_eq!(restored.country_instance("ZZZ"), edge.new_instance);
    assert!(restored.was_tag("ZZZ", "AAA"));
    assert_eq!(restored.script_country_name("ZZZ"), Some("united"));
    assert_eq!(restored.province_name_override(1), Some("new name"));
    assert!(restored.identity_events().is_empty());
}
#[test]
fn current_save_requires_lineage_even_without_formations() {
    let w = world();
    let mut save = serde_json::json!(crate::SaveEnvelope {
        schema_version: crate::SAVE_SCHEMA_VERSION,
        module_id: "eu4".into(),
        content_root: "mini".into(),
        rules_selection: w.rules_selection().clone(),
        opening_date: date(),
        debug_tainted: false,
        game: crate::SavedGame::capture(&w, &crate::Simulation::new(date()), "AAA")
    });
    let decode =
        |s: &serde_json::Value| crate::SaveCodec::decode_json(&serde_json::to_vec(s).unwrap());
    decode(&save).unwrap();
    save["game"].as_object_mut().unwrap().remove("lineage");
    assert!(decode(&save).is_err());
}

#[test]
fn formation_checkpoint_rejects_pre_reselection_protocol() {
    use crate::{
        Simulation,
        lockstep::{Checkpoint, FrameError, Host},
    };
    let opening = world();
    let mut w = opening.clone();
    w.change_tag_atomic("AAA", "ZZZ", date()).unwrap();
    let host = Host::local(&mut w, 1, Some("ZZZ")).unwrap();
    let checkpoint = host.checkpoint(&w, &Simulation::new(date())).unwrap();
    let mut old = serde_json::to_value(&checkpoint).unwrap();
    old["protocol"] = 27.into();
    let previous: Checkpoint = serde_json::from_value(old).unwrap();
    assert!(matches!(
        previous.restore(&opening, 1),
        Err(FrameError::Checkpoint)
    ));
    let (restored, _, _) = checkpoint.restore(&opening, 1).unwrap();
    assert!(restored.was_tag("ZZZ", "AAA"));
}

#[test]
fn formation_moves_campaign_control_and_luck_once() {
    use crate::{
        ModifierKey, ModifierValue, Money,
        campaign::{CampaignOptions, CampaignRules},
    };
    let mut w = world().with_campaign_rules(CampaignRules {
        historical: vec!["AAA".into(), "BBB".into()],
        modifiers: [
            (
                "difficulty_easy_player".into(),
                [(ModifierKey::Diplomats, ModifierValue::Flat(Money::ONE))].into(),
            ),
            (
                "luck".into(),
                [(ModifierKey::Diplomats, ModifierValue::Flat(Money::from(3)))].into(),
            ),
        ]
        .into(),
        ..Default::default()
    });
    w.configure_campaign(CampaignOptions::parse("easy", "historical", None).unwrap())
        .unwrap();
    w.set_local_control(Some("AAA"));
    let base = w.diplomat_capacity("DDD");
    assert_eq!(w.diplomat_capacity("AAA"), base + 1);
    assert_eq!(w.diplomat_capacity("BBB"), base + 3);
    assert!(w.change_tag_atomic("AAA", "BBB", date()).is_err());
    w.change_tag_atomic("AAA", "YYY", date()).unwrap();
    w.change_tag_atomic("BBB", "ZZZ", date()).unwrap();
    assert_eq!(w.diplomat_capacity("YYY"), base + 1);
    assert_eq!(w.diplomat_capacity("ZZZ"), base + 3);
    assert_eq!(w.diplomat_capacity("AAA"), base);
}

#[test]
fn privateering_truce_victor_follows_the_country_after_a_tag_change() {
    let mut w = world();
    let mut truce = crate::Truce::new(
        ["AAA".into(), "CCC".into()],
        date().checked_add_days(30).unwrap(),
    );
    truce.victor = Some("AAA".into());
    w.war_state.truces.push(truce);
    w.change_tag_atomic("AAA", "ZZZ", date()).unwrap();
    let t = w.truce_between("CCC", "ZZZ").unwrap();
    assert!(t.valid_terms());
    assert_eq!(t.victor.as_deref(), Some("ZZZ"));
}

#[test]
fn v28_rejects_lost_war_taxes_or_truce_terms_after_formation() {
    use crate::{SaveCodec, SaveEnvelope, SavedGame, Simulation};
    let opening = world();
    let mut w = opening.clone();
    let capture = |w: &World, tag| {
        serde_json::json!(SaveEnvelope {
            schema_version: 28,
            module_id: "eu4".into(),
            content_root: "mini".into(),
            rules_selection: w.rules_selection().clone(),
            opening_date: date(),
            debug_tainted: false,
            game: SavedGame::capture(w, &Simulation::new(date()), tag)
        })
    };
    assert!(capture(&w, "AAA")["game"].get("required_state").is_none());
    w.set_war_taxes("AAA", true, 2).unwrap();
    let mut truce = crate::Truce::new(
        ["AAA".into(), "CCC".into()],
        date().checked_add_days(30).unwrap(),
    );
    truce.victor = Some("AAA".into());
    w.war_state.truces.push(truce);
    w.change_tag_atomic("AAA", "ZZZ", date()).unwrap();
    let saved = capture(&w, "ZZZ");
    let load = |s: &serde_json::Value| {
        SaveCodec::decode_json(&serde_json::to_vec(s).unwrap())
            .unwrap()
            .game
            .restore(&opening)
    };
    assert_eq!(
        saved["game"]["required_state"],
        serde_json::json!({"war_taxes":1, "truce_victors":1})
    );
    let restored = load(&saved).unwrap().world;
    assert!(restored.war_taxes_enabled("ZZZ"));
    assert_eq!(
        restored
            .truce_between("ZZZ", "CCC")
            .unwrap()
            .victor
            .as_deref(),
        Some("ZZZ")
    );
    let mut damaged = saved.clone();
    damaged["game"]["wars"]["truces"][0]
        .as_object_mut()
        .unwrap()
        .remove("victor")
        .unwrap();
    assert!(load(&damaged).is_err());
    let mut damaged = saved;
    let country = damaged["game"]["countries"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|c| c["finances"]["war_taxes"] == true)
        .unwrap();
    country["finances"]
        .as_object_mut()
        .unwrap()
        .remove("war_taxes");
    assert!(load(&damaged).is_err());
}
