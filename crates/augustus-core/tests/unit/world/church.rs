// SPDX-License-Identifier: GPL-3.0-only
use super::*;
use crate::{
    CenterCondition, CenterRule, ChurchAspect, Country, Faith, FaithChangeOrigin, FaithFeatures,
    FaithSwitchState, ModifierKey, ModifierValue, Province, ProvinceKind, ReligionRules,
    script::{EffectStmt, ModifierDef, ScriptCatalog, TimedModifier},
    world::trade::test_fixtures::military_rules,
};
fn date() -> GameDate {
    GameDate::new(1520, 1, 1).unwrap()
}
fn fixture(active: bool) -> World {
    let mut catalog = ScriptCatalog::default();
    let mut countries = vec![];
    let mut provinces = BTreeMap::new();
    let mut religions = ReligionRules::default();
    let mut positions = BTreeMap::new();
    for (id, tag, faith) in [
        (1, "AAA", "protestant"),
        (2, "BBB", "reformed"),
        (3, "CCC", "catholic"),
        (4, "DDD", "sunni"),
        (5, "EEE", "pagan"),
        (6, "FFF", "catholic"),
        (118, "PAP", "catholic"),
    ] {
        let mut country = Country::new(tag);
        country.religion = Some(faith.into());
        country.capital = Some(id);
        countries.push(country);
        let mut p = Province::new(ProvinceKind::Land);
        p.owner = Some(tag.into());
        p.controller = p.owner.clone();
        p.religion = Some(if id > 2 { "catholic" } else { faith }.into());
        p.development.tax = Some(3);
        p.development.production = Some(3);
        p.development.manpower = Some(4);
        positions.insert(id, [if id == 6 { 300 } else { id }, 1]);
        provinces.insert(id, p);
        religions.faiths.insert(
            faith.into(),
            Faith {
                group: "christian".into(),
                ..Default::default()
            },
        );
        let mut feature = FaithFeatures {
            religion: faith.into(),
            group: "christian".into(),
            ..Default::default()
        };
        if active && faith == "protestant" {
            feature.switches.insert(ChurchPower, FaithSwitchState::Yes);
        }
        if faith == "sunni" {
            feature
                .switches
                .insert(crate::FaithResourceKind::Piety, FaithSwitchState::Yes);
        }
        catalog.faith_rules.features.insert(faith.into(), feature);
    }
    let rules = &mut catalog.faith_rules;
    rules.params.church_max = Some(200_000_000);
    rules.church.rate_micro = 100_000;
    rules.church.slots = 3;
    for name in ["a", "b", "c", "d", "anglican_aspect"] {
        let buff = format!("{name}_buff");
        catalog.modifiers.insert(
            buff.clone(),
            ModifierDef {
                id: buff.clone(),
                values: match name {
                    "a" => [(
                        ModifierKey::WarscoreCostVsOtherReligion,
                        ModifierValue::Permille(-100),
                    )]
                    .into(),
                    "b" => [(
                        ModifierKey::WarTaxesCostModifier,
                        ModifierValue::Permille(-1000),
                    )]
                    .into(),
                    _ => [(ModifierKey::ChurchPowerModifier, ModifierValue::Permille(1))].into(),
                },
                power_values: vec![],
                invalid_keys: vec![],
                unsupported_keys: vec![],
            },
        );
        rules.church.aspects.insert(
            name.into(),
            ChurchAspect {
                cost_micro: 100_000_000,
                potential: if name == "anglican_aspect" {
                    crate::script::TriggerExpr::HasAspect(name.into(), true)
                } else {
                    crate::script::TriggerExpr::Always(true)
                },
                effect: vec![EffectStmt::AddModifier {
                    id: buff,
                    duration: Some(3650),
                    hidden: true,
                }],
                modifiers: vec![(
                    ModifierKey::ChurchPowerModifier,
                    ModifierValue::Permille(10),
                )],
                ai: Default::default(),
            },
        );
    }
    for name in ["protestant", "reformed"] {
        rules.centers.insert(
            name.into(),
            CenterRule {
                distance: 150,
                speed_micro: 2_500_000,
                base: 2_000_000,
                weights: vec![(
                    0,
                    CenterCondition::Modifier("religious_zeal_at_conv".into()),
                )],
            },
        );
    }
    let ids = provinces.keys().copied().collect::<Vec<_>>();
    let mut w = World::new(countries, provinces, ids, [], military_rules(), [])
        .unwrap()
        .with_state_maintenance(Default::default(), 1000, positions)
        .unwrap()
        .with_script_catalog(catalog)
        .with_religion_rules(religions);
    w.initialize_religions(date());
    w
}
fn credit(w: &mut World) {
    w.script_change(
        &ScopeContext::country("AAA"),
        &EffectStmt::AddFaithResource {
            kind: ChurchPower,
            delta_micro: 300_000_000,
        },
        date(),
        None,
    )
    .unwrap();
    assert_eq!(
        w.faith_resource("AAA", ChurchPower).unwrap().value_micro,
        200_000_000
    );
}
fn apply(w: &mut World, a: AspectChange) {
    let rev = w.faith_resources("AAA").unwrap().revision();
    w.change_church_aspect("AAA", a.clone(), rev, date())
        .unwrap();
    assert_eq!(
        w.change_church_aspect("AAA", a, rev, date()),
        Err(Block::StaleQuote)
    );
}
#[test]
fn church_eligibility_and_interactions() {
    let w = fixture(false);
    assert_eq!(
        w.quote_church_aspect("AAA", &AspectChange::Add("a".into()), 0, date()),
        Err(Block::Inactive)
    );
    let view = |t| crate::query::build_faith_resources(&w, t, date(), None, false);
    assert!(view("AAA").aspects.is_empty());
    assert_eq!(view("CCC").religion.as_deref(), Some("catholic"));
    assert_eq!(
        view("DDD").resource.unwrap().kind,
        crate::FaithResourceKind::Piety
    );
    assert!(!view("EEE").conversions.is_empty());
    let w = fixture(true);
    let v = crate::query::build_faith_resources(&w, "AAA", date(), None, false);
    assert_eq!(v.aspects.len(), 4);
    assert!(
        v.aspects
            .iter()
            .all(|r| r.block == Some(Block::Insufficient))
    );
    assert_eq!(
        w.quote_church_aspect(
            "AAA",
            &AspectChange::Add("anglican_aspect".into()),
            0,
            date()
        ),
        Err(Block::ConditionFailed)
    );
}
#[test]
fn church_slots_buffs_and_conversion() {
    use AspectChange::*;
    let mut w = fixture(true);
    let monthly = w.faith_monthly_breakdown("AAA", date(), None).unwrap();
    assert_eq!(
        monthly.gross_income_micro,
        w.monthly_monarch_power("AAA").unwrap().iter().sum::<i64>() * 100_000
    );
    credit(&mut w);
    apply(&mut w, Add("a".into()));
    apply(&mut w, Add("b".into()));
    credit(&mut w);
    apply(&mut w, Add("c".into()));
    assert!(
        w.quote_church_aspect(
            "AAA",
            &Add("d".into()),
            w.faith_resources("AAA").unwrap().revision(),
            date()
        )
        .is_err()
    );
    apply(
        &mut w,
        Replace {
            old: "a".into(),
            new: "d".into(),
        },
    );
    let saved = w.capture_church_power_and_reformation();
    w.restore_church_power_and_reformation(saved, date())
        .unwrap();
    assert_eq!(w.script_state.country_modifiers["AAA"].len(), 4);
    w.expire_script_modifiers(date().checked_add_days(3650).unwrap(), None);
    assert!(!w.script_state.country_modifiers.contains_key("AAA"));
    assert_eq!(w.church_account("AAA").unwrap().selected.len(), 3);
    assert_eq!(
        w.country_modifier_breakdown("AAA", ModifierKey::ChurchPowerModifier)
            .unwrap()
            .entries
            .len(),
        3
    );
    apply(&mut w, Remove("b".into()));
    w.change_state_religion("AAA", "catholic", date(), FaithChangeOrigin::Manual, None)
        .unwrap();
    assert!(w.church_account("AAA").is_none());
    assert!(w.faith_resources("AAA").unwrap().balance().is_none());
}
#[test]
fn church_centers_reserve_and_finish() {
    let mut w = fixture(true);
    w.papacy.reformation_centers =
        BTreeMap::from([(1, "protestant".into()), (2, "reformed".into())]);
    w.script_state.province_modifiers.insert(
        5,
        vec![TimedModifier {
            id: "religious_zeal_at_conv".into(),
            hidden: false,
            expires_on: None,
        }],
    );
    let trade = w.capture_trade_propagation();
    w.spread_reformation(date());
    let targets = w
        .church
        .centers
        .values()
        .filter_map(|t| t.target)
        .collect::<BTreeSet<_>>();
    assert_eq!(targets, BTreeSet::from([3, 4]));
    for i in 1..40 {
        w.spread_reformation(date().checked_add_months(i).unwrap());
    }
    assert!(
        targets
            .iter()
            .all(|&id| w.provinces[&id].religion.as_deref() != Some("catholic"))
    );
    assert_eq!(w.capture_trade_propagation(), trade);
}

#[test]
fn church_script_unlock_does_not_grant_a_player_unlock_command() {
    use crate::script::TriggerExpr;
    let mut w = fixture(true);
    let ctx = ScopeContext::country("AAA");
    let id = "anglican_aspect".to_string();
    let unlock = AspectChange::Unlock(id.clone());
    assert_eq!(
        w.change_church_aspect("AAA", unlock.clone(), 0, date()),
        Err(Block::UnsupportedEffect)
    );
    for action in [unlock, AspectChange::Add(id.clone())] {
        w.script_change(&ctx, &EffectStmt::ChurchAspect(action), date(), None)
            .unwrap();
    }
    let eval = Evaluator::new(&w, date(), None);
    for check in [
        TriggerExpr::UsesFaithResource(ChurchPower),
        TriggerExpr::HasAspect(id, true),
        TriggerExpr::AspectCount(1),
    ] {
        assert!(eval.eval_bool(&ctx, &check));
    }
    assert_eq!(w.faith_resource("AAA", ChurchPower).unwrap().value_micro, 0);
    w.script_change(
        &ctx,
        &EffectStmt::ChurchAspect(AspectChange::Remove("random".into())),
        date(),
        None,
    )
    .unwrap();
    assert!(w.church_account("AAA").is_none());
}

#[test]
fn church_invalidated_target_releases_progress() {
    let mut w = fixture(true);
    w.papacy.reformation_centers.insert(1, "protestant".into());
    w.spread_reformation(date());
    let old = w.church.centers[&1].target.unwrap();
    w.script_state.province_modifiers.insert(
        old,
        vec![TimedModifier {
            id: "religious_zeal_at_conv".into(),
            hidden: false,
            expires_on: None,
        }],
    );
    w.spread_reformation(date().checked_add_months(1).unwrap());
    let p = &w.church.centers[&1];
    assert_ne!(p.target.unwrap(), old);
    assert_eq!(p.progress_micro, 2_500_000);
    let mut invalid = w.capture_church_power_and_reformation();
    invalid.centers.get_mut(&1).unwrap().progress_micro = 100_000_000;
    let previous = w.capture_church_power_and_reformation();
    assert_eq!(
        w.restore_church_power_and_reformation(invalid, date()),
        Err(Block::InvalidState)
    );
    assert_eq!(previous, w.capture_church_power_and_reformation());
}

#[test]
fn m7c_church_roundtrip() {
    let mut w = fixture(true);
    credit(&mut w);
    apply(&mut w, AspectChange::Add("a".into()));
    w.papacy.reformation_centers =
        BTreeMap::from([(1, "protestant".into()), (2, "reformed".into())]);
    w.spread_reformation(date());
    let expected = w.capture_church_power_and_reformation();
    assert_eq!(
        expected
            .centers
            .values()
            .filter_map(|p| p.target)
            .collect::<BTreeSet<_>>()
            .len(),
        2
    );
    let saved = crate::SavedGame::capture(&w, &crate::Simulation::new(date()), "AAA");
    let saved: crate::SavedGame =
        serde_json::from_slice(&serde_json::to_vec(&saved).unwrap()).unwrap();
    let restored = saved.restore(&fixture(true)).unwrap().world;
    assert_eq!(restored.capture_church_power_and_reformation(), expected);
    assert_eq!(restored.faith_resources("AAA"), w.faith_resources("AAA"));

    use crate::lockstep::{Checkpoint, FrameError, Host};
    let host = Host::local(&mut w, 1, Some("AAA")).unwrap();
    let checkpoint = host
        .checkpoint(&w, &crate::Simulation::new(date()))
        .unwrap();
    let mut old = serde_json::to_value(&checkpoint).unwrap();
    for protocol in 27..crate::lockstep::PROTOCOL_VERSION {
        old["protocol"] = protocol.into();
        let previous: Checkpoint = serde_json::from_value(old.clone()).unwrap();
        assert!(matches!(
            previous.restore(&fixture(true), 1),
            Err(FrameError::Checkpoint)
        ));
    }
    let (resumed, _, _) = checkpoint.restore(&fixture(true), 1).unwrap();
    assert_eq!(resumed.capture_church_power_and_reformation(), expected);
}

#[test]
fn m7c_focused_observer_privacy() {
    use crate::sync::{SeatFrame, SeatSyncTarget as Target};
    let mut w = fixture(true);
    credit(&mut w);
    apply(&mut w, AspectChange::Add("a".into()));
    w.papacy.reformation_centers.insert(1, "protestant".into());
    w.spread_reformation(date());
    let id = w.church.centers[&1].target.unwrap();
    let project = |seat, level| {
        let mut vis = vec![1; 119];
        vis[id as usize] = level;
        w.extract_seat_baseline(
            seat,
            &vis,
            SeatFrame {
                date: date(),
                humans: &["AAA"],
                events: &[],
            },
        )
        .0
        .initial
    };
    let player = project(Target::Country("AAA".into()), 2);
    let e = player.extensions().unwrap();
    assert!(
        e.court_version.contains_key("AAA")
            && e.succession_version.contains_key("AAA")
            && e.church_version.contains_key("AAA")
            && e.interaction_version.contains_key("AAA")
    );
    assert_eq!(e.reformation_progress[&1], Some((id, 0)));
    let obs = project(
        Target::Observer {
            focus: Some("AAA".into()),
        },
        1,
    );
    let e = obs.extensions().cloned().unwrap_or_default();
    assert!(
        e.court_version.is_empty()
            && e.succession_version.is_empty()
            && e.church_version.is_empty()
            && e.interaction_version.is_empty()
            && e.reformation_progress.is_empty()
    );
}

#[test]
fn m7c_mcp_church_war_modifiers() {
    use crate::debug::protocol::{SessionEvents, SessionRead};
    use serde_json::json;
    let mut w = fixture(true);
    let sim = crate::Simulation::new(date());
    credit(&mut w);
    assert_eq!(w.war_taxes_monthly_cost("AAA"), Some(2));
    let mut session = SessionEvents::default();
    for key in ["a", "b"] {
        let read = SessionRead {
            world: &w,
            simulation: &sim,
            player: Some("AAA"),
            events: None,
            status: json!({}),
            country_name: &str::to_owned,
            province_name: &|id| id.to_string(),
        };
        let rows = read.legal("faith_resources", &Default::default()).unwrap();
        let row = rows["actions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["args"]["action"]["Add"] == key)
            .unwrap();
        assert_eq!(row["available"], true);
        session
            .execute(
                &mut w,
                &sim,
                Some("AAA"),
                "change_church_aspect",
                row["args"].as_object().unwrap(),
            )
            .unwrap();
    }
    assert_eq!(w.war_taxes_monthly_cost("AAA"), Some(0));
    w = w.with_opening_wars(
        vec![crate::OpeningWarSpec {
            started_on: date(),
            casus_belli: Default::default(),
            attackers: vec![("AAA".into(), date())],
            defenders: vec![("CCC".into(), date())],
        }],
        vec![],
    );
    w.countries.get_mut("AAA").unwrap().monarch_power.mil = 5;
    session
        .execute(
            &mut w,
            &sim,
            Some("AAA"),
            "set_war_taxes",
            json!({"active":true,"monthly_mil":0}).as_object().unwrap(),
        )
        .unwrap();
    w.settle_war_taxes();
    assert_eq!(w.countries["AAA"].monarch_power.mil, 5);
    assert_eq!(w.religious_warscore_factor("AAA", "CCC"), 900);
    assert_eq!(w.religious_warscore_factor("AAA", "AAA"), 1000);
    apply(&mut w, AspectChange::Remove("a".into()));
    // No cleanup script in this catalog. Only the permanent entry is removed.
    assert_eq!(w.religious_warscore_factor("AAA", "CCC"), 900);
    w.expire_script_modifiers(date().checked_add_days(3650).unwrap(), None);
    assert_eq!(w.religious_warscore_factor("AAA", "CCC"), 1000);
    assert_eq!(w.war_taxes_monthly_cost("AAA"), Some(2));
    w.settle_war_taxes();
    assert_eq!(w.countries["AAA"].monarch_power.mil, 3);
}

#[test]
fn saved_unlock_survives_conversion_and_does_not_replay_equipment() {
    let mut w = fixture(true);
    credit(&mut w);
    apply(&mut w, AspectChange::Add("a".into()));
    let id = "anglican_aspect";
    let save = crate::SavedGame::capture(&w, &crate::Simulation::new(date()), "AAA");
    let mut json = serde_json::to_value(&save).unwrap();
    json["church"]["accounts"]["AAA"]["unlocked"] = serde_json::json!([id]);
    let legacy: crate::SavedGame = serde_json::from_value(json).unwrap();
    assert!(legacy.restore(&fixture(true)).is_err());
    let mut current = serde_json::to_value(save).unwrap();
    current["script"]["country_flags"]["AAA"] =
        serde_json::json!(["unlocked_church_aspect_anglican_aspect"]);
    let mut restored = serde_json::from_value::<crate::SavedGame>(current)
        .unwrap()
        .restore(&fixture(true))
        .unwrap()
        .world;
    let flag = "unlocked_church_aspect_anglican_aspect";
    assert!(restored.script_state().country_flags["AAA"].contains(flag));
    assert!(restored.church_account("AAA").unwrap().unlocked.is_empty());
    assert_eq!(restored.faith_resources("AAA"), w.faith_resources("AAA"));
    assert_eq!(
        restored.script_state().country_modifiers["AAA"],
        w.script_state().country_modifiers["AAA"]
    );
    apply(
        &mut restored,
        AspectChange::Replace {
            old: "a".into(),
            new: id.into(),
        },
    );
    let later = date().checked_add_days(7).unwrap();
    let save = crate::SavedGame::capture(&restored, &crate::Simulation::new(later), "AAA");
    let mut again = save.restore(&fixture(true)).unwrap().world;
    assert_eq!(again.script_state().country_modifiers["AAA"].len(), 2);
    assert_eq!(
        again.script_state().country_modifiers["AAA"],
        restored.script_state().country_modifiers["AAA"]
    );
    assert_eq!(
        again.faith_resources("AAA"),
        restored.faith_resources("AAA")
    );
    again
        .change_state_religion("AAA", "catholic", later, FaithChangeOrigin::Manual, None)
        .unwrap();
    assert!(again.church_account("AAA").is_none());
    assert!(again.script_state().country_flags["AAA"].contains(flag));
    assert_eq!(again.script_state().country_modifiers["AAA"].len(), 2);
}

#[test]
fn aspect_failure_discards_cost_selection_rng_and_notifications() {
    use crate::{Command, EventSink};
    let mut w = fixture(true);
    credit(&mut w);
    apply(&mut w, AspectChange::Add("a".into()));
    let mut catalog = w.script_catalog().clone();
    let effects = &mut catalog
        .faith_rules
        .church
        .aspects
        .get_mut("b")
        .unwrap()
        .effect;
    effects.insert(
        0,
        EffectStmt::Random {
            chance_milli: 1000,
            body: vec![
                EffectStmt::SetCountryFlag("announced".into()),
                EffectStmt::RemoveModifier("a_buff".into()),
            ],
        },
    );
    effects.push(EffectStmt::AddModifier {
        id: "a_buff".into(),
        duration: Some(u32::MAX),
        hidden: false,
    });
    let mut w = w.with_script_catalog(catalog);
    let before = w.clone();
    let revision = w.faith_resources("AAA").unwrap().revision();
    let action = AspectChange::Replace {
        old: "a".into(),
        new: "b".into(),
    };
    assert_eq!(
        w.quote_church_aspect("AAA", &action, revision, date()),
        Err(Block::Overflow)
    );
    let mut sink = EventSink::default();
    assert!(
        w.execute_with_events(
            Command::ChangeChurchAspect {
                country: "AAA".into(),
                action,
                revision
            },
            date(),
            Some(&mut sink)
        )
        .is_err()
    );
    assert_eq!(sink.latest_seq(), 0);
    assert_eq!(
        serde_json::to_value(w.script_state()).unwrap(),
        serde_json::to_value(before.script_state()).unwrap()
    );
    assert_eq!(w.faith_resources("AAA"), before.faith_resources("AAA"));
    assert_eq!(w.church_account("AAA"), before.church_account("AAA"));
    assert_eq!(w.change_log().revision, before.change_log().revision);
}

#[test]
fn ai_observes_the_same_potential_and_effects_as_player_quotes() {
    use crate::script::TriggerExpr;
    let mut w = fixture(true);
    w.install_opening_faith_history(
        "AAA",
        &[
            crate::FaithHistoryOp::SetReligion("protestant".into()),
            crate::FaithHistoryOp::Adjust {
                kind: ChurchPower,
                delta_micro: 120_000_000,
            },
        ],
    )
    .unwrap();
    let mut catalog = w.script_catalog().clone();
    let defs = &mut catalog.faith_rules.church.aspects;
    defs.get_mut("a").unwrap().ai.base_milli = 3000;
    defs.get_mut("a").unwrap().potential = TriggerExpr::HasCountryFlag("absent".into());
    let b = defs.get_mut("b").unwrap();
    b.ai.base_milli = 2000;
    b.effect.push(EffectStmt::SetCountryFlag("chosen".into()));
    let mut w = w.with_script_catalog(catalog);
    let crate::QueryResponse::FaithResources(view) = w.execute_query(
        &crate::sync::SeatSyncTarget::Country("AAA".into()),
        &[],
        Default::default(),
        date(),
        &crate::QueryRequest::FaithResources,
    ) else {
        panic!("missing faith view")
    };
    assert!(
        !view
            .aspects
            .iter()
            .any(|row| row.action == AspectChange::Add("a".into()))
    );
    assert!(
        view.aspects
            .iter()
            .any(|row| row.action == AspectChange::Add("b".into()) && row.block.is_none())
    );
    crate::Simulation::new(date()).advance_days_observe_with_events(&mut w, 31, None);
    assert!(w.church_account("AAA").unwrap().selected.contains("b"));
    assert!(w.script_state().country_flags["AAA"].contains("chosen"));
}
