// SPDX-License-Identifier: GPL-3.0-only
use augustus_core::{
    Command, SavedGame, Simulation, SubjectKind, World,
    debug::{DebugCommand, DebugContext, execute_debug, protocol::SessionEvents},
    script::{Evaluator, GeographicTarget, ScopeContext, ScopeTarget, TriggerExpr},
};
use augustus_eu4::assets::{
    dlc::{RulesPreset, assemble_rules},
    mods::ModCatalog,
};
use serde_json::json;

#[test]
#[ignore = "requires EU4_GAME_DIR (1.37.5 Base1375Free)"]
fn real_m7d_formation_chains() {
    let root = std::path::PathBuf::from(std::env::var_os("EU4_GAME_DIR").unwrap());
    let mounted = assemble_rules(
        &root,
        &ModCatalog::default(),
        RulesPreset::Base1375Free.selection(),
    )
    .unwrap();
    let opening = mounted.opening(None, None, None).unwrap();
    let date = opening.start_date();
    let sim = Simulation::new(date);
    let content = opening.state();
    // Set the campaign's technology and religious prerequisites once, leaving all decision definitions intact.
    let mut data = json!(augustus_core::SaveEnvelope {
        schema_version: augustus_core::SAVE_SCHEMA_VERSION,
        rules_selection: content.rules_selection().clone(),
        module_id: "eu4".into(),
        content_root: "real".into(),
        opening_date: date,
        debug_tainted: false,
        game: SavedGame::capture(content, &sim, "ENG")
    });
    for c in data["game"]["countries"].as_array_mut().unwrap() {
        if matches!(
            c["tag"].as_str(),
            Some("KNI" | "MLO" | "ENG" | "CAS" | "MOS" | "BRA")
        ) {
            c["adm_tech"] = json!(18);
            c["legitimacy_milli"] = json!(100000);
            if c["tag"] == "KNI" {
                c["idea_groups"] =
                    json!([{"group":"trade_ideas","purchased":3,"paid":[400,380,360]}]);
            }
            if c["tag"] == "BRA" {
                c["religion"] = json!("protestant");
                c["monarch_power"]["mil"] = json!(500);
            }
        }
    }
    let start = augustus_core::SaveCodec::decode_json(&serde_json::to_vec(&data).unwrap())
        .unwrap()
        .game
        .restore(content)
        .unwrap()
        .world;
    drop(data);
    let mut failures = Vec::new();
    for (tag, new, id, required, regions, junior) in [
        (
            "KNI",
            "KOJ",
            "kingdom_of_jerusalem",
            &[364, 379, 1854][..],
            &[][..],
            None,
        ),
        (
            "MLO",
            "ITA",
            "italian_nation",
            &[101, 104, 116, 118][..],
            &["italy_region"][..],
            None,
        ),
        (
            "ENG",
            "GBR",
            "british_nation",
            &[237, 234, 248, 251, 236],
            &[],
            None,
        ),
        (
            "ENG",
            "GBR",
            "british_nation_diplomatically",
            &[],
            &[],
            Some("SCO"),
        ),
        (
            "CAS",
            "SPA",
            "spanish_nation",
            &[213, 214, 215, 216, 224, 219, 220, 223],
            &["iberia_region"],
            None,
        ),
        (
            "CAS",
            "SPA",
            "spanish_nation_diplomatically",
            &[223],
            &["iberia_region"],
            Some("ARA"),
        ),
        (
            "MOS",
            "RUS",
            "russian_nation",
            &[295, 310, 294, 301, 306],
            &[],
            None,
        ),
        (
            "BRA",
            "PRU",
            "form_kingdom_of_prussia",
            &[41, 43],
            &[],
            None,
        ),
        (
            "BRA",
            "GER",
            "german_nation",
            &[50, 57, 65, 70, 67, 85, 75, 44, 61],
            &["north_german_region", "south_german_region"],
            None,
        ),
    ] {
        let mut sim = Simulation::new(date);
        let mut w = start.clone();
        let mut player = Some(tag.into());
        let mut tainted = false;
        let mut provinces = required.to_vec();
        let humans = [tag];
        let ev = Evaluator::new(&w, date, Some(&humans));
        for region in regions {
            let expr = TriggerExpr::Region(GeographicTarget::Name((*region).into()));
            provinces.extend(w.province_entries().filter_map(|(&p, row)| {
                let owner = row.owner.as_deref()?;
                if new == "SPA" && owner != "GRA" {
                    return None;
                }
                ev.eval_bool(&ScopeContext::new(ScopeTarget::Province(p)), &expr)
                    .then_some(p)
            }));
        }
        provinces.sort_unstable();
        provinces.dedup();
        for province in provinces {
            let owned = w.province(province).unwrap().owner.as_deref() == Some(tag);
            let mut ctx = DebugContext {
                world: &mut w,
                simulation: &mut sim,
                player: &mut player,
                debug_tainted: &mut tainted,
            };
            execute_debug(
                &mut ctx,
                if owned {
                    DebugCommand::AddCore {
                        province,
                        country: None,
                    }
                } else {
                    DebugCommand::OwnProvince {
                        province,
                        country: None,
                        with_core: true,
                    }
                },
            )
            .unwrap();
        }
        if new == "KOJ" {
            let area = w.area_of(379).unwrap();
            if !w.is_state(tag, area) {
                let expected = w.quote_area_status(tag, area, true, date).unwrap();
                w.execute(
                    Command::SetAreaStatus {
                        country: tag.into(),
                        expected,
                    },
                    date,
                )
                .unwrap();
            }
        }
        if let Some(subject) = junior {
            let mut d = w.diplomacy().clone();
            d.add_subject(tag, subject, SubjectKind::PersonalUnion);
            w = w.with_diplomacy(d);
        }
        let ev = Evaluator::new(&w, date, Some(&humans));
        let def = &w.script_catalog().decisions[id];
        let context = ScopeContext::country(tag);
        let status = ev.decision_status(tag, def);
        if !status.1 {
            eprintln!(
                "{id}: status={status:?}, allow={:?}",
                ev.eval_tri(&context, &def.allow)
            );
            for condition in [&def.potential, &def.allow] {
                if let TriggerExpr::And(parts) = condition {
                    for part in parts.iter().filter(|e| !ev.eval_bool(&context, e)) {
                        eprintln!("{id} failed: {part:?}");
                    }
                }
            }
            failures.push(id);
            continue;
        }
        let old_ideas = w.effective_national_ideas(tag).map(|n| n.id.clone());
        let mut events = SessionEvents::default();
        events
            .execute(
                &mut w,
                &sim,
                Some(tag),
                "enact_decision",
                json!({"decision_id":id}).as_object().unwrap(),
            )
            .unwrap();
        assert!(w.was_tag(new, tag), "{id}");
        let read = augustus_core::debug::protocol::SessionRead {
            world: &w,
            simulation: &sim,
            player: Some(new),
            events: None,
            status: json!({}),
            country_name: &str::to_owned,
            province_name: &|i| i.to_string(),
        };
        let result = read
            .query("was_tag", json!({"old_tag":tag}).as_object().unwrap())
            .unwrap();
        assert_eq!(result["was_tag"], true);
        for fleet in w.fleets().values().filter(|fleet| fleet.country == new) {
            if let Some(admiral) = fleet.admiral {
                assert_eq!(w.generals()[&admiral].country, new, "{id} admiral");
            }
        }
        if junior == Some("ARA") {
            assert!(w.diplomacy().senior_union_with("SPA", "NAP"));
            assert_eq!(w.monarch_identity("NAP"), w.monarch_identity("SPA"));
        }
        assert_eq!(w.owned_land_provinces(tag).count(), 0);
        if let Some(subject) = junior {
            assert_eq!(w.owned_land_provinces(subject).count(), 0);
        }
        assert_eq!(
            w.effective_national_ideas(new).map(|n| n.id.clone()),
            old_ideas
        );
        if new == "PRU" {
            boost(&mut w, &sim);
        }
        if w.script_state()
            .scheduled_events
            .iter()
            .any(|e| e.event_id == "ideagroups.1" && e.target_country == new)
        {
            sim.advance_days(&mut w, 1, Some(new));
        }
        if let Some(p) = w
            .script_state()
            .pending_events
            .iter()
            .find(|e| e.target_country == new && e.event_id == "ideagroups.1")
        {
            let mut pending = SavedGame::capture(&w, &sim, new);
            if new == "KOJ" {
                // A v25 player may have saved between forming the country and choosing.
                let bytes = serde_json::to_vec(&augustus_core::SaveEnvelope {
                    schema_version: 25,
                    module_id: "eu4".into(),
                    content_root: "real".into(),
                    opening_date: date,
                    rules_selection: content.rules_selection().clone(),
                    debug_tainted: false,
                    game: pending,
                })
                .unwrap();
                let restored = augustus_core::SaveCodec::decode_json(&bytes)
                    .unwrap()
                    .game
                    .restore(content)
                    .unwrap();
                assert_eq!(
                    restored
                        .world
                        .script_state()
                        .pending_events
                        .iter()
                        .filter(
                            |event| event.target_country == new && event.event_id == "ideagroups.1"
                        )
                        .map(|event| event.instance_id)
                        .collect::<Vec<_>>(),
                    [p.instance_id]
                );
                pending = SavedGame::capture(&restored.world, &restored.simulation, new);
            }
            let choices = if new == "KOJ" {
                &[(0, None), (1, None), (0, Some("sunni")), (1, Some("sunni"))][..]
            } else {
                &[(0, None), (1, None)][..]
            };
            for &(option_index, conversion) in choices {
                let mut branch = match pending.clone().restore(content) {
                    Ok(restored) => restored.world,
                    Err(e) => {
                        eprintln!("{id}: restore failed: {e:?}");
                        failures.push(id);
                        break;
                    }
                };
                assert!(branch.was_tag(new, tag));
                assert_eq!(branch.country_instance(new), w.country_instance(new));
                let now = sim.clock().date();
                if let Some(faith) = conversion {
                    branch
                        .change_state_religion(
                            new,
                            faith,
                            now,
                            augustus_core::FaithChangeOrigin::Script,
                            None,
                        )
                        .unwrap();
                }
                assert_eq!(
                    branch.effective_national_ideas(new).map(|n| &n.id),
                    old_ideas.as_ref()
                );
                if new == "KOJ" {
                    assert_eq!(
                        Evaluator::new(&branch, now, None).eval_tri(
                            &ScopeContext::country(new),
                            &TriggerExpr::ReligionGroup("christian".into())
                        ),
                        conversion.is_none().into()
                    );
                }
                branch
                    .execute(
                        Command::ResolveEventOption {
                            country: new.into(),
                            instance_id: p.instance_id,
                            option_index,
                        },
                        now,
                    )
                    .unwrap();
                let national = branch.effective_national_ideas(new).unwrap();
                if option_index == 1 {
                    assert_eq!(Some(&national.id), old_ideas.as_ref());
                } else if new == "ITA" {
                    assert_eq!(national.id, "ITA_ideas");
                } else if new == "KOJ" {
                    assert_eq!(
                        national.id == "jerusalem_ideas",
                        conversion.is_none(),
                        "{}",
                        national.id
                    );
                }
                if new == "KOJ" {
                    let purchased = start.country(tag).unwrap().idea_groups();
                    assert_eq!(purchased[0].paid, [400, 380, 360]);
                    assert_eq!(branch.country(new).unwrap().idea_groups(), purchased);
                    assert_eq!(branch.national_idea_progress(new), Some((1, false)));
                    assert!(Evaluator::new(&branch, now, None).eval_bool(
                        &ScopeContext::country(new),
                        &TriggerExpr::HasIdea(national.ideas[0].id.clone())
                    ));
                }
            }
        } else if matches!(new, "ITA" | "KOJ") {
            eprintln!("{new} missing ideagroups.1");
            failures.push(id);
        }
        if !failures.contains(&id) {
            eprintln!("{id} => {new} passed");
        }
    }
    assert!(failures.is_empty(), "{failures:?}");
}
fn boost(w: &mut World, sim: &Simulation) {
    let date = sim.clock().date();
    let (m, i) = ("militarization_mechanic", "boost_militarization");
    let quote = w
        .quote_government_interaction("PRU", m, i, date, None)
        .unwrap();
    assert!(quote.available, "{quote:?}");
    w.execute(
        Command::UseGovernmentInteraction {
            country: "PRU".into(),
            mechanic_id: m.into(),
            interaction_id: i.into(),
            expected: quote.expected.unwrap(),
        },
        date,
    )
    .unwrap();
}
